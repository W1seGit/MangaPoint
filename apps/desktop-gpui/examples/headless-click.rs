//! Private Wayland input for headless.py. The runner passes its already
//! connected compositor socket as stdin. Never open a display from the
//! environment, including when the runner or compositor is unavailable.
#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    use std::os::{fd::AsFd, unix::net::UnixStream};
    use std::time::{Duration, Instant};
    use wayland_client::{
        Connection, Dispatch, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_pointer::{Axis, AxisSource, ButtonState},
            wl_registry,
        },
    };
    use wayland_protocols_wlr::virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as Manager,
        zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as Pointer,
    };

    struct State;
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    delegate_noop!(State: ignore Manager);
    delegate_noop!(State: ignore Pointer);

    // Everything, including an entire held drag, goes through the one
    // connection supplied on stdin. Reject malformed input before moving.
    enum Gesture {
        Click,
        Scroll(i32),
        Drag(u32, u32),
        Hover,
        Hold,
    }
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [x, y, action @ ..] = args.as_slice() else {
        anyhow::bail!("Missing coordinates")
    };
    let xy = |x: &str, y: &str| -> anyhow::Result<(u32, u32)> {
        let (x, y) = (x.parse()?, y.parse()?);
        anyhow::ensure!(x < 1440 && y < 900, "Point outside the comparison output");
        Ok((x, y))
    };
    let (x, y) = xy(x, y)?;
    let action = match action {
        [] => Gesture::Click,
        [op] if op == "hold" => Gesture::Hold,
        [op] if op == "hover" => Gesture::Hover,
        [op, lines] if op == "scroll" => {
            let n: i32 = lines.parse()?;
            anyhow::ensure!(
                (1..=100).contains(&n.unsigned_abs()),
                "Invalid scroll amount"
            );
            Gesture::Scroll(n)
        }
        [op, a, b] if op == "drag" => {
            let (x2, y2) = xy(a, b)?;
            Gesture::Drag(x2, y2)
        }
        _ => anyhow::bail!("Expected X Y [hover | hold | scroll STEPS | drag X Y]"),
    };
    let socket = UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    socket.peer_addr()?;
    let connection = Connection::from_socket(socket)?;
    let (globals, queue) = registry_queue_init::<State>(&connection)?;
    let handle = queue.handle();
    let manager: Manager = globals.bind(&handle, 1..=1, ())?;
    let pointer = manager.create_virtual_pointer(None, &handle, ());
    let start = Instant::now();
    let now = || start.elapsed().as_millis() as u32;
    let frame = |ms| -> anyhow::Result<()> {
        pointer.frame();
        connection.roundtrip()?;
        std::thread::sleep(Duration::from_millis(ms));
        Ok(())
    };
    frame(100)?;
    pointer.motion_absolute(now(), x, y, 1440, 900);
    frame(180)?;
    match action {
        Gesture::Scroll(steps) => {
            for _ in 0..steps.unsigned_abs() {
                let direction = steps.signum();
                pointer.axis_source(AxisSource::Wheel);
                pointer.axis_discrete(
                    now(),
                    Axis::VerticalScroll,
                    15. * f64::from(direction),
                    direction,
                );
                frame(20)?;
            }
            // Let the last notch finish before moving the pointer out of
            // the scroll pane. Leaving it early cancels the remaining motion.
            std::thread::sleep(Duration::from_millis(180));
        }
        Gesture::Click | Gesture::Hold | Gesture::Drag(..) => {
            const BTN_LEFT: u32 = 0x110;
            pointer.button(now(), BTN_LEFT, ButtonState::Pressed);
            frame(90)?;
            if matches!(action, Gesture::Hold) {
                // Let the animation settle, then give the runner a bounded
                // interval to capture this exact state before the release.
                frame(240)?;
                println!("pressed");
                frame(1150)?;
            }
            if let Gesture::Drag(to_x, to_y) = action {
                for i in 1..=18 {
                    let at = |a, b| (a * (18 - i) + b * i) / 18;
                    pointer.motion_absolute(now(), at(x, to_x), at(y, to_y), 1440, 900);
                    frame(16)?;
                }
            }
            pointer.button(now(), BTN_LEFT, ButtonState::Released);
            frame(90)?;
        }
        Gesture::Hover => {}
    }
    if !matches!(action, Gesture::Hover) {
        // A neutral point below the panels avoids leaving a header hovered.
        pointer.motion_absolute(now(), 10, 823, 1440, 900);
        frame(50)?;
    }
    pointer.destroy();
    connection.flush()?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    panic!("The private Wayland comparison requires Linux");
}
