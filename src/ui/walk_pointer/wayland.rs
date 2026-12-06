//! A private event queue on GPUI's Wayland connection. GPUI continues to own
//! and dispatch the window, keyboard, and ordinary pointer queues.
use anyhow::{Context, Result, bail, ensure};
use gpui::Window;
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ops::Deref,
    ptr::NonNull,
    rc::Rc,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    backend::{Backend, ObjectId},
    delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{wl_buffer, wl_compositor, wl_pointer, wl_registry, wl_seat, wl_shm, wl_surface},
};
use wayland_protocols::wp::{
    cursor_shape::v1::client::{
        wp_cursor_shape_device_v1 as shape, wp_cursor_shape_manager_v1 as shapes,
    },
    pointer_constraints::zv1::client::{
        zwp_locked_pointer_v1 as lock, zwp_pointer_constraints_v1 as constraints,
    },
    relative_pointer::zv1::client::{
        zwp_relative_pointer_manager_v1 as manager, zwp_relative_pointer_v1 as relative,
    },
};

pub(in crate::ui) struct Capture {
    resources: Rc<Resources>,
    queue: EventQueue<State>,
    pub(super) overlay_painted: Rc<Cell<bool>>,
    state: State,
    seat: wl_seat::WlSeat,
    pointer: wl_pointer::WlPointer,
    lock: lock::ZwpLockedPointerV1,
    motion: relative::ZwpRelativePointerV1,
    shape: Option<shape::WpCursorShapeDeviceV1>,
    started: Instant,
    hidden_at: Option<(u32, bool)>,
}

#[derive(Default)]
struct State {
    pointer_available: bool,
    target: u32,
    serial: Option<u32>,
    active: bool,
    unlocked: bool,
    delta: [f32; 2],
    punched: bool,
}

/// Registry and the restore cursor live for the GPUI window's lifetime. A
/// wl_surface used as a cursor must stay alive after unlocking the pointer.
pub(in crate::ui) struct Resources {
    conn: Connection,
    globals: GlobalList,
    queue: RefCell<EventQueue<State>>,
    constraints: constraints::ZwpPointerConstraintsV1,
    manager: manager::ZwpRelativePointerManagerV1,
    shapes: Option<shapes::WpCursorShapeManagerV1>,
    arrow: Option<ThemeCursor>,
}

struct ThemeCursor {
    surface: wl_surface::WlSurface,
    _theme: wayland_cursor::CursorTheme,
    image: wl_buffer::WlBuffer,
    hotspot: (i32, i32),
}

impl Resources {
    fn new(window: &Window) -> Result<Self> {
        let RawDisplayHandle::Wayland(display) = window.display_handle()?.as_raw() else {
            bail!("No Wayland connection for this window");
        };
        // The editor owns this cache and releases it along with its window.
        // Guest backends borrow the display and never disconnect it.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init(&conn)?;
        let qh = queue.handle();
        let constraints = globals
            .bind(&qh, 1..=1, ())
            .context("Wayland compositor lacks pointer constraints")?;
        let manager = globals
            .bind(&qh, 1..=1, ())
            .context("Wayland compositor lacks relative pointer input")?;
        let shapes = globals.bind(&qh, 1..=1, ()).ok();
        let arrow = if shapes.is_none() {
            let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 3..=3, ())?;
            let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ())?;
            let scale = window.scale_factor().ceil().max(1.) as i32;
            let mut theme = wayland_cursor::CursorTheme::load(&conn, shm, 24 * scale as u32)?;
            let (image, hotspot) = ["default", "left_ptr"]
                .into_iter()
                .find_map(|name| {
                    let cursor = theme.get_cursor(name)?;
                    let image = &cursor[0];
                    let (x, y) = image.hotspot();
                    Some((image.deref().clone(), (x as i32 / scale, y as i32 / scale)))
                })
                .context("No arrow cursor in the Wayland cursor theme")?;
            let surface = compositor.create_surface(&qh, ());
            surface.set_buffer_scale(scale);
            Some(ThemeCursor {
                surface,
                _theme: theme,
                image,
                hotspot,
            })
        } else {
            None
        };
        Ok(Self {
            conn,
            globals,
            queue: RefCell::new(queue),
            constraints,
            manager,
            shapes,
            arrow,
        })
    }
}

impl Drop for Resources {
    fn drop(&mut self) {
        if let Some(cursor) = &self.arrow {
            cursor.surface.destroy();
        }
        if let Some(shapes) = &self.shapes {
            shapes.destroy();
        }
        self.manager.destroy();
        self.constraints.destroy();
        let _ = self.conn.flush();
    }
}

impl Capture {
    pub(super) fn new(
        window: &Window,
        surface: NonNull<c_void>,
        cache: &mut Option<Rc<Resources>>,
    ) -> Result<Self> {
        if cache.is_none() {
            *cache = Some(Rc::new(Resources::new(window)?));
        }
        let resources = Rc::clone(cache.as_ref().unwrap());
        let surface_id = unsafe {
            ObjectId::from_ptr(wl_surface::WlSurface::interface(), surface.as_ptr().cast())
        }?;
        let surface = wl_surface::WlSurface::from_id(&resources.conn, surface_id)?;
        // Each capture has its own queue so an old Unlock queued during teardown
        // cannot terminate a later session.
        resources
            .queue
            .borrow_mut()
            .dispatch_pending(&mut State::default())?;
        let mut queue = resources.conn.new_event_queue();
        let qh = queue.handle();
        let seat: wl_seat::WlSeat = resources
            .globals
            .bind(&qh, 5..=5, ())
            .context("No Wayland pointer seat")?;
        let mut state = State {
            target: surface.id().protocol_id(),
            ..Default::default()
        };
        queue.roundtrip(&mut state)?;
        if !state.pointer_available {
            seat.release();
            resources.conn.flush()?;
            bail!("This Wayland seat has no pointer");
        }

        let pointer = seat.get_pointer(&qh, ());
        let motion = resources.manager.get_relative_pointer(&pointer, &qh, ());
        let lock = resources.constraints.lock_pointer(
            &surface,
            &pointer,
            None,
            constraints::Lifetime::Oneshot,
            &qh,
            (),
        );
        let shape = resources
            .shapes
            .as_ref()
            .map(|shapes| shapes.get_pointer(&pointer, &qh, ()));
        let mut capture = Self {
            resources,
            queue,
            overlay_painted: Rc::new(Cell::new(false)),
            state,
            seat,
            pointer,
            lock,
            motion,
            shape,
            started: Instant::now(),
            hidden_at: None,
        };
        capture.queue.roundtrip(&mut capture.state)?;
        Ok(capture)
    }

    pub(super) fn input(&mut self) -> Result<([f32; 2], bool)> {
        // The host event loop already reads the shared socket.
        self.queue.dispatch_pending(&mut self.state)?;
        ensure!(
            !self.state.unlocked && self.state.pointer_available,
            "Wayland released mouse capture"
        );
        ensure!(
            self.state.active || self.started.elapsed() < Duration::from_secs(2),
            "Wayland did not grant mouse capture"
        );
        if self.state.active
            && let Some(serial) = self.state.serial
            && self.hidden_at != Some((serial, self.overlay_painted.get()))
        {
            self.pointer.set_cursor(serial, None, 0, 0);
            self.resources.conn.flush()?;
            self.hidden_at = Some((serial, self.overlay_painted.get()));
        }
        Ok((
            std::mem::take(&mut self.state.delta),
            std::mem::take(&mut self.state.punched),
        ))
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.lock.destroy();
        if let Some(serial) = self.state.serial {
            if let Some(shape) = &self.shape {
                shape.set_shape(serial, shape::Shape::Default);
            } else if let Some(arrow) = &self.resources.arrow {
                self.pointer.set_cursor(
                    serial,
                    Some(&arrow.surface),
                    arrow.hotspot.0,
                    arrow.hotspot.1,
                );
                arrow.surface.attach(Some(&arrow.image), 0, 0);
                arrow.surface.damage(0, 0, i32::MAX, i32::MAX);
                arrow.surface.commit();
            }
        }
        if let Some(shape) = &self.shape {
            shape.destroy();
        }
        self.motion.destroy();
        self.pointer.release();
        self.seat.release();
        let _ = self.resources.conn.flush();
    }
}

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

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        {
            state.pointer_available = capabilities.contains(wl_seat::Capability::Pointer);
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface, serial, ..
            } if surface.id().protocol_id() == state.target => state.serial = Some(serial),
            wl_pointer::Event::Leave { .. } => state.serial = None,
            wl_pointer::Event::Button {
                button: 0x110, // Linux input BTN_LEFT
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } if state.active => state.punched = true,
            _ => {}
        }
    }
}

impl Dispatch<relative::ZwpRelativePointerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &relative::ZwpRelativePointerV1,
        event: relative::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let relative::Event::RelativeMotion {
            dx_unaccel,
            dy_unaccel,
            ..
        } = event
            && state.active
        {
            state.delta[0] += dx_unaccel as f32;
            state.delta[1] += dy_unaccel as f32;
        }
    }
}

impl Dispatch<lock::ZwpLockedPointerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &lock::ZwpLockedPointerV1,
        event: lock::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            lock::Event::Locked => state.active = true,
            lock::Event::Unlocked => {
                state.active = false;
                state.unlocked = true;
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore constraints::ZwpPointerConstraintsV1);
delegate_noop!(State: ignore manager::ZwpRelativePointerManagerV1);
delegate_noop!(State: ignore shapes::WpCursorShapeManagerV1);
delegate_noop!(State: ignore shape::WpCursorShapeDeviceV1);

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
