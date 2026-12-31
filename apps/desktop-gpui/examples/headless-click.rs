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
        protocol::{wl_pointer::ButtonState, wl_registry},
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

    let mut args = std::env::args().skip(1);
    let mut coordinate = || {
        args.next()
            .ok_or_else(|| anyhow::anyhow!("Missing coordinate"))?
            .parse::<u32>()
            .map_err(anyhow::Error::from)
    };
    let (x, y) = (coordinate()?, coordinate()?);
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
    for state in [ButtonState::Pressed, ButtonState::Released] {
        const BTN_LEFT: u32 = 0x110;
        pointer.button(now(), BTN_LEFT, state);
        frame(90)?;
    }
    pointer.motion_absolute(now(), 10, 10, 1440, 900);
    frame(50)?;
    pointer.destroy();
    connection.flush()?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    panic!("The private Wayland comparison requires Linux");
}
