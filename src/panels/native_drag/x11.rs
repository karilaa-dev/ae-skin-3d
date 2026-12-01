//! The Xdnd source owns a short-lived X window and serves the file URI until
//! the drop target acknowledges completion. It never claims the UI connection's
//! event queue or starts a second event loop on the GPUI thread.
use anyhow::{Context, Result};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    NONE, atom_manager,
    connection::Connection,
    protocol::{Event, xproto::*},
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

atom_manager! {
    Atoms: AtomsCookie {
        XdndAware, XdndProxy, XdndSelection, XdndActionList, XdndActionCopy, XdndActionMove,
        XdndEnter, XdndPosition, XdndStatus, XdndLeave, XdndDrop, XdndFinished,
        URI_LIST: b"text/uri-list", TARGETS,
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Target {
    window: Window,
    proxy: Window,
    version: u32,
}

struct Source {
    conn: RustConnection,
    root: Window,
    window: Window,
    atoms: Atoms,
    uri_list: Vec<u8>,
    escape: Option<u8>,
    started: Instant,
    server_time: u32,
}

impl Source {
    fn new(path: &Path) -> Result<Self> {
        let mut uri = url::Url::from_file_path(path)
            .map_err(|_| anyhow::anyhow!("The selected path cannot be exported as a file URI"))?
            .to_string()
            .into_bytes();
        uri.extend_from_slice(b"\r\n");
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id()?;
        conn.create_window(
            0,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?
        .check()?;
        let atoms = Atoms::new(&conn)?.reply()?;
        conn.change_property32(
            PropMode::REPLACE,
            window,
            atoms.XdndActionList,
            AtomEnum::ATOM,
            &[atoms.XdndActionCopy],
        )?;
        conn.flush()?;
        let server_time = loop {
            if let Event::PropertyNotify(change) = conn.wait_for_event()? {
                break change.time;
            }
        };
        let started = Instant::now();
        conn.set_selection_owner(window, atoms.XdndSelection, server_time)?
            .check()?;
        let keys = conn.setup();
        let mapping = conn
            .get_keyboard_mapping(keys.min_keycode, keys.max_keycode - keys.min_keycode + 1)?
            .reply()?;
        let escape = mapping
            .keysyms
            .chunks(mapping.keysyms_per_keycode.max(1) as usize)
            .position(|keys| keys.contains(&0xff1b))
            .map(|key| keys.min_keycode + key as u8);
        conn.flush()?;
        Ok(Self {
            conn,
            root,
            window,
            atoms,
            uri_list: uri,
            escape,
            server_time,
            started,
        })
    }

    fn property(&self, window: Window, atom: Atom) -> Result<Option<u32>> {
        let reply = self
            .conn
            .get_property(false, window, atom, AtomEnum::ANY, 0, 1)?
            .reply()?;
        Ok(reply.value32().and_then(|mut values| values.next()))
    }

    fn target(&self, mut child: Window) -> Option<Target> {
        let mut target = None;
        // Walk through reparenting WMs and nested widget X windows. Prefer the
        // innermost aware client and honor a verified XdndProxy.
        while child != NONE {
            if let Some(version) = self.property(child, self.atoms.XdndAware).ok().flatten()
                && version >= 3
            {
                let proxy = self
                    .property(child, self.atoms.XdndProxy)
                    .ok()
                    .flatten()
                    .filter(|proxy| {
                        *proxy != NONE
                            && self.property(*proxy, self.atoms.XdndProxy).ok().flatten()
                                == Some(*proxy)
                    })
                    .unwrap_or(child);
                target = Some(Target {
                    window: child,
                    proxy,
                    version: version.min(5),
                });
            }
            child = self.conn.query_pointer(child).ok()?.reply().ok()?.child;
        }
        target
    }

    fn message(&self, to: Target, kind: Atom, data: [u32; 5]) -> Result<()> {
        let event = ClientMessageEvent::new(32, to.window, kind, data);
        self.conn
            .send_event(false, to.proxy, EventMask::NO_EVENT, event)?;
        self.conn.flush()?;
        Ok(())
    }

    fn selection_request(&self, request: SelectionRequestEvent) -> Result<()> {
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let mut result = NONE;
        if request.selection == self.atoms.XdndSelection {
            if request.target == self.atoms.URI_LIST {
                self.conn.change_property8(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    self.atoms.URI_LIST,
                    &self.uri_list,
                )?;
                result = property;
            } else if request.target == self.atoms.TARGETS {
                self.conn.change_property32(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    AtomEnum::ATOM,
                    &[self.atoms.URI_LIST, self.atoms.TARGETS],
                )?;
                result = property;
            }
        }
        self.conn.send_event(
            false,
            request.requestor,
            EventMask::NO_EVENT,
            SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: request.time,
                requestor: request.requestor,
                selection: request.selection,
                target: request.target,
                property: result,
            },
        )?;
        self.conn.flush()?;
        Ok(())
    }

    fn timestamp(&self) -> u32 {
        self.server_time
            .wrapping_add(self.started.elapsed().as_millis() as u32)
    }

    fn run(&self) -> Result<()> {
        let mut target: Option<Target> = None;
        let mut accepted = false;
        let mut last_position = None;
        let mut offered_action = self.atoms.XdndActionCopy;
        let mut drop_time = None;
        let mut last_offer = Instant::now();
        loop {
            while let Some(event) = self.conn.poll_for_event()? {
                match event {
                    Event::SelectionRequest(request) => self.selection_request(request)?,
                    Event::SelectionClear(_) => return Ok(()),
                    Event::ClientMessage(msg) if msg.type_ == self.atoms.XdndStatus => {
                        let [owner, flags, _, _, action] = msg.data.as_data32();
                        if target.is_some_and(|t| t.window == owner || t.proxy == owner) {
                            accepted = flags & 1 != 0 && action == offered_action;
                        }
                    }
                    Event::ClientMessage(msg)
                        if msg.type_ == self.atoms.XdndFinished && drop_time.is_some() =>
                    {
                        return Ok(());
                    }
                    _ => {}
                }
            }
            if let Some(time) = drop_time {
                if Instant::now().duration_since(time) > Duration::from_secs(5) {
                    return Ok(());
                }
            } else {
                let pointer = self.conn.query_pointer(self.root)?.reply()?;
                let escape = if let Some(key) = self.escape {
                    self.conn.query_keymap()?.reply()?.keys[(key / 8) as usize] & (1 << (key % 8))
                        != 0
                } else {
                    false
                };
                let action = if pointer.mask.contains(KeyButMask::SHIFT) {
                    self.atoms.XdndActionMove
                } else {
                    self.atoms.XdndActionCopy
                };
                if action != offered_action {
                    if let Some(previous) = target.take() {
                        self.message(previous, self.atoms.XdndLeave, [self.window, 0, 0, 0, 0])?;
                    }
                    // Advertise exactly the requested action. File managers may
                    // otherwise default to moving a skin on the same volume.
                    self.conn.change_property32(
                        PropMode::REPLACE,
                        self.window,
                        self.atoms.XdndActionList,
                        AtomEnum::ATOM,
                        &[action],
                    )?;
                    offered_action = action;
                    accepted = false;
                }
                let position = (pointer.root_x, pointer.root_y, pointer.child, action);
                // GTK can read the file URI asynchronously before accepting it.
                // Re-offer a stationary pointer if the initial status declined.
                if last_position != Some(position)
                    || (target.is_some()
                        && !accepted
                        && last_offer.elapsed() >= Duration::from_millis(100))
                {
                    last_offer = Instant::now();
                    let next = self.target(pointer.child);
                    if target != next {
                        if let Some(prev) = target {
                            self.message(prev, self.atoms.XdndLeave, [self.window, 0, 0, 0, 0])?;
                        }
                        target = next;
                        accepted = false;
                        if let Some(to) = target {
                            self.message(
                                to,
                                self.atoms.XdndEnter,
                                [self.window, to.version << 24, self.atoms.URI_LIST, 0, 0],
                            )?;
                        }
                    }
                    if let Some(to) = target {
                        let coords = (u32::from(pointer.root_x as u16) << 16)
                            | u32::from(pointer.root_y as u16);
                        self.message(
                            to,
                            self.atoms.XdndPosition,
                            [self.window, 0, coords, self.timestamp(), action],
                        )?;
                    }
                    last_position = Some(position);
                }
                if escape || !pointer.mask.contains(KeyButMask::BUTTON1) {
                    if let Some(to) = target {
                        if accepted && !escape {
                            self.message(
                                to,
                                self.atoms.XdndDrop,
                                [self.window, 0, self.timestamp(), 0, 0],
                            )?;
                            drop_time = Some(Instant::now());
                        } else {
                            self.message(to, self.atoms.XdndLeave, [self.window, 0, 0, 0, 0])?;
                            return Ok(());
                        }
                    } else {
                        return Ok(());
                    }
                }
            }
            thread::sleep(Duration::from_millis(12));
        }
    }
}

pub(super) fn drag_file(path: &Path) -> Result<()> {
    Source::new(path)?
        .run()
        .context("Exporting the library item with X11 drag and drop")
}

/// When a file manager overlaps the editor, the physical pointer can leave our
/// native window while GPUI's captured mouse event still has client coordinates.
pub(super) fn pointer_over(window: Window) -> bool {
    thread_local! {
        static DISPLAY: Option<(RustConnection, usize)> = x11rb::connect(None).ok();
    }
    DISPLAY.with(|display| {
        let Some((conn, screen)) = display else {
            return true;
        };
        let mut parent = conn.setup().roots[*screen].root;
        loop {
            if parent == window {
                return true;
            }
            let Some(pointer) = conn
                .query_pointer(parent)
                .ok()
                .and_then(|query| query.reply().ok())
            else {
                return true;
            };
            if pointer.child == NONE {
                return false;
            }
            parent = pointer.child;
        }
    })
}
