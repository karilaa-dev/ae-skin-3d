use anyhow::{Result, ensure};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection,
    protocol::{
        Event,
        xinput::{self, ConnectionExt as _},
        xproto::{self, ConnectionExt as _, GrabMode, GrabStatus},
    },
    rust_connection::RustConnection,
};

pub(in crate::ui) struct Capture {
    conn: RustConnection,
    root: u32,
    origin: [i16; 2],
}

impl Capture {
    pub(super) fn new(window: u32) -> Result<Self> {
        let (conn, _) = x11rb::connect(None)?;
        let root = conn.get_geometry(window)?.reply()?.root;
        let pointer = conn.query_pointer(root)?.reply()?;
        let version = conn.xinput_xi_query_version(2, 1)?.reply()?;
        ensure!(
            version.major_version >= 2,
            "XInput 2 is required for mouse capture"
        );
        conn.xinput_xi_select_events(
            root,
            &[xinput::EventMask {
                deviceid: xinput::Device::ALL_MASTER.into(),
                mask: vec![xinput::XIEventMask::RAW_MOTION | xinput::XIEventMask::RAW_BUTTON_PRESS],
            }],
        )?
        .check()?;

        // A transparent grab cursor also works on servers without XFixes.
        let bitmap = conn.generate_id()?;
        let gc = conn.generate_id()?;
        let cursor = conn.generate_id()?;
        conn.create_pixmap(1, bitmap, window, 1, 1)?.check()?;
        conn.create_gc(gc, bitmap, &xproto::CreateGCAux::new().foreground(0))?
            .check()?;
        conn.poly_fill_rectangle(
            bitmap,
            gc,
            &[xproto::Rectangle {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            }],
        )?
        .check()?;
        conn.create_cursor(cursor, bitmap, bitmap, 0, 0, 0, 0, 0, 0, 0, 0)?
            .check()?;
        let status = conn
            .grab_pointer(
                false,
                window,
                xproto::EventMask::BUTTON_PRESS,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
                window,
                cursor,
                CURRENT_TIME,
            )?
            .reply()?
            .status;
        ensure!(
            status == GrabStatus::SUCCESS,
            "Mouse capture is busy ({status:?})"
        );
        // All three resources are automatically freed with this dedicated connection.
        Ok(Self {
            conn,
            root,
            origin: [pointer.root_x, pointer.root_y],
        })
    }

    pub(super) fn input(&mut self) -> Result<([f32; 2], bool)> {
        let mut delta = [0.; 2];
        let mut punched = false;
        while let Some(event) = self.conn.poll_for_event()? {
            if let Event::ButtonPress(button) = &event {
                punched |= button.detail == 1;
            } else if let Event::XinputRawButtonPress(button) = &event {
                punched |= button.detail == 1;
            } else if let Event::XinputRawMotion(motion) = event {
                // XI packs just the active axes, and may report a single axis.
                let mask = motion.valuator_mask.first().copied().unwrap_or_default();
                let mut values = motion.axisvalues_raw.iter();
                for (axis, sum) in delta.iter_mut().enumerate() {
                    if mask & (1 << axis) != 0
                        && let Some(v) = values.next()
                    {
                        *sum += (f64::from(v.integral) + f64::from(v.frac) / 4_294_967_296.) as f32;
                    }
                }
            }
        }
        Ok((delta, punched))
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.conn.ungrab_pointer(CURRENT_TIME);
        // GPUI may also hide the normal window cursor after a movement key.
        // Give it actual absolute motion after the grab, even if the user only
        // used the keyboard and the original position is already under the mouse.
        let adjacent_x = if self.origin[0] > 0 {
            self.origin[0] - 1
        } else {
            1
        };
        let _ = self
            .conn
            .warp_pointer(NONE, self.root, 0, 0, 0, 0, adjacent_x, self.origin[1]);
        let _ = self
            .conn
            .warp_pointer(NONE, self.root, 0, 0, 0, 0, self.origin[0], self.origin[1]);
        if let Ok(cookie) = self.conn.get_input_focus() {
            let _ = cookie.reply();
        }
    }
}
