//! What the log says about a controller that connects, on SDL's virtual joysticks.

use super::*;

/// A virtual joystick; the caller detaches it.
///
/// # Safety
/// SDL's gamepad subsystem is up, on this thread.
unsafe fn attach(
    kind: SDL_JoystickType,
    name: &CStr,
    (vendor, product): (u16, u16),
) -> SDL_JoystickID {
    // SAFETY: the caller's promise; the descriptor and its name outlive the call.
    unsafe {
        let mut desc: SDL_VirtualJoystickDesc = std::mem::zeroed();
        desc.version = std::mem::size_of::<SDL_VirtualJoystickDesc>() as u32;
        desc.r#type = kind.0 as u16;
        desc.vendor_id = vendor;
        desc.product_id = product;
        desc.naxes = SDL_GAMEPAD_AXIS_COUNT.0 as u16;
        desc.nbuttons = SDL_GAMEPAD_BUTTON_COUNT.0 as u16;
        desc.button_mask = (1u32 << SDL_GAMEPAD_BUTTON_COUNT.0) - 1;
        desc.axis_mask = (1u32 << SDL_GAMEPAD_AXIS_COUNT.0) - 1;
        desc.name = name.as_ptr();
        let id = SDL_AttachVirtualJoystick(&desc);
        assert_ne!(id.0, 0, "{}", crate::sdl::error());
        id
    }
}

/// Hands every waiting event to the controllers, as the app's loops do.
fn poll(pads: &mut Gamepads) {
    // SAFETY: event polling on the thread that started SDL; a zeroed event is valid.
    unsafe {
        let mut event: SDL_Event = std::mem::zeroed();
        while SDL_PollEvent(&mut event) {
            pads.note_joystick(&event);
        }
    }
}

#[test]
fn a_controller_that_connects_is_logged_once() {
    let _sdl = crate::sdl::TEST_LOCK.lock().unwrap();
    // SAFETY: SDL calls on this test's thread.
    unsafe {
        assert!(SDL_Init(SDL_INIT_GAMEPAD), "{}", crate::sdl::error());
        let mut pads = Gamepads::default();
        poll(&mut pads);
        pads.arrivals.clear();
        let id = attach(SDL_JOYSTICK_TYPE_GAMEPAD, c"Test\npad", (0x3537, 0x10b8));
        poll(&mut pads);
        assert!(pads.arrivals.is_empty(), "a gamepad: {:?}", pads.arrivals);
        pads.added(id).unwrap();
        pads.added(id).unwrap();
        // SDL cleans names up itself; a line break it leaves stays one line.
        assert_eq!(pads.arrivals.len(), 1, "{:?}", pads.arrivals);
        let line = &pads.arrivals[0];
        assert!(
            line.starts_with(&format!("controller {}: \"", id.0)),
            "{line}"
        );
        assert!(
            line.ends_with(" 3537:10b8, type standard, virtual"),
            "{line}"
        );
        assert!(!line.contains('\n'), "{line}");

        // Steam's own controller stands for the one in the hand.
        pads.arrivals.clear();
        let steam = attach(SDL_JOYSTICK_TYPE_GAMEPAD, c"Steam pad", (0x28de, 0x11ff));
        pads.added(steam).unwrap();
        assert_eq!(pads.arrivals.len(), 1, "{:?}", pads.arrivals);
        assert!(
            pads.arrivals[0].ends_with(", through Steam Input"),
            "{}",
            pads.arrivals[0]
        );

        pads.close_all();
        SDL_DetachVirtualJoystick(id);
        SDL_DetachVirtualJoystick(steam);
        poll(&mut pads);
        SDL_QuitSubSystem(SDL_INIT_GAMEPAD);
    }
}

#[test]
fn a_joystick_without_a_gamepad_layout_is_logged_as_not_used() {
    let _sdl = crate::sdl::TEST_LOCK.lock().unwrap();
    // SAFETY: SDL calls on this test's thread.
    unsafe {
        assert!(SDL_Init(SDL_INIT_GAMEPAD), "{}", crate::sdl::error());
        let mut pads = Gamepads::default();
        poll(&mut pads);
        pads.arrivals.clear();
        let id = attach(SDL_JOYSTICK_TYPE_WHEEL, c"Test wheel", (0x1234, 0xabcd));
        assert!(!SDL_IsGamepad(id));
        poll(&mut pads);
        assert_eq!(pads.arrivals.len(), 1, "{:?}", pads.arrivals);
        let line = &pads.arrivals[0];
        assert!(
            line.starts_with(&format!(
                "joystick {}: \"Test wheel\" 1234:abcd, type wheel, virtual: not used",
                id.0
            )),
            "{line}"
        );
        // The GUID: vendor and product, low byte first.
        assert!(line.contains("34120000cdab0000"), "{line}");
        assert!(pads.pads.is_empty());

        SDL_DetachVirtualJoystick(id);
        poll(&mut pads);
        assert_eq!(pads.arrivals.len(), 1, "gone: {:?}", pads.arrivals);
        assert_eq!(left_out(id), None);
        SDL_QuitSubSystem(SDL_INIT_GAMEPAD);
    }
}

/// The mark is only a mark where the GUID has a vendor: without one the name stands there.
#[test]
fn the_reader_comes_from_the_mark_in_the_guid() {
    let guid = |text: &CStr| {
        // SAFETY: a constant C string.
        unsafe { SDL_StringToGUID(text.as_ptr()) }
    };
    assert_eq!(
        reader(&guid(c"0300000037350000b810000010016800")),
        "read by SDL's own driver"
    );
    assert_eq!(
        reader(&guid(c"0300000037350000b810000010010000")),
        "read by the system's driver"
    );
    assert_eq!(
        reader(&guid(c"03000000686868686868686868686800")),
        "read by the system's driver"
    );
}
