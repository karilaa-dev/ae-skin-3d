//! Visible parts are laid out as the front of the player, with the player's right on the left.
mod figure;

use super::{controls::Action, *};
use gpui_kit::{
    base::{Button as HitRegion, StyledExt as _},
    component::{Sizable, checkbox::Checkbox, popover::Popover, tooltip::Tooltip},
};

struct Region {
    base: (&'static str, &'static str),
    outer: (&'static str, &'static str),
    // Each cell has a 24 × 24 target. The artwork within it follows the silhouette.
    face: &'static figure::Face,
    origin: [u8; 2],
    inset: [u8; 4], // left, top, right, bottom
}

const LOCK_TARGET: f32 = 24.;

const REGIONS: [Region; 6] = [
    Region {
        base: ("Head", "Head"),
        outer: ("Helmet", "Hat"),
        face: &figure::HEAD,
        origin: [24, 0],
        inset: [2, 4, 2, 0],
    },
    Region {
        base: ("RightArm", "Right arm"),
        outer: ("RightArmArmor", "Right sleeve"),
        face: &figure::ARM,
        origin: [0, 24],
        inset: [12, 0, 0, 0],
    },
    Region {
        base: ("Chest", "Torso"),
        outer: ("ChestArmor", "Jacket"),
        face: &figure::TORSO,
        origin: [24, 24],
        inset: [0, 0, 0, 0],
    },
    Region {
        base: ("LeftArm", "Left arm"),
        outer: ("LeftArmArmor", "Left sleeve"),
        face: &figure::ARM,
        origin: [48, 24],
        inset: [0, 0, 12, 0],
    },
    Region {
        base: ("RightLeg", "Right leg"),
        outer: ("RightLegArmor", "Right trouser layer"),
        face: &figure::LEG,
        origin: [12, 48],
        inset: [12, 0, 0, 0],
    },
    Region {
        base: ("LeftLeg", "Left leg"),
        outer: ("LeftLegArmor", "Left trouser layer"),
        face: &figure::LEG,
        origin: [36, 48],
        inset: [0, 0, 12, 0],
    },
];

impl EditorWindow {
    pub(super) fn parts_picker(
        &self,
        modal_open: bool,
        floating: bool,
        rem: Pixels,
        cx: &Context<Self>,
    ) -> AnyElement {
        let disabled = self.action_disabled(&Action::PartPanel);
        let open = self.layers_open && !disabled && !modal_open;
        let label = SharedString::from(self.app.tr("Visible parts"));
        let trigger =
            super::chrome::button("part-vis", super::chrome::Look::Ghost, open, disabled, cx)
                .size(ui_size(super::chrome::ICON_BUTTON))
                .px_0()
                .aria_expanded(open)
                .accessibility_label(label.clone())
                .tooltip(super::chrome::tip(label))
                .child(self.glyph("parts", cx.theme().foreground, super::chrome::ICON));
        let pill_bounds = StyleRefinement::default()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_end()
            .pr(ui_size(3.));
        if disabled && floating {
            return div()
                .refine_style(&pill_bounds)
                .child(trigger)
                .into_any_element();
        } else if disabled {
            return trigger.into_any_element();
        }
        let inset = ui_size(super::floating::INSET).to_pixels(rem);
        let canvas = self.viewport.canvas_bounds(self.app.settings.view_mode);
        let bounds = canvas.inset(inset);
        // Leave room below the trigger even when a short canvas needs a scrolling palette.
        let trigger_height = if floating {
            ui_size(super::chrome::ICON_BUTTON + 6. + 4.).to_pixels(rem) + px(2.)
        } else {
            px(0.)
        };
        Popover::new("visible-parts-popover")
            .boundary(bounds)
            .when(floating, |popup| {
                popup.anchor(Anchor::TopCenter).trigger_style(pill_bounds)
            })
            .open(open)
            .overlay_closable(!self.parts_locked)
            .track_focus(&self.parts_focus)
            .p_0()
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open, _, cx| {
                this.layers_open = *open;
                if *open {
                    this.app.editor.end();
                    this.menu = None;
                }
                cx.notify();
            }))
            .when(open, |popover| {
                popover.child(
                    div()
                        .id("parts-scroll")
                        .track_focus(&self.parts_focus)
                        .max_w(bounds.size.width.max(px(1.)))
                        .max_h((bounds.size.height - trigger_height).max(px(1.)))
                        .p_2()
                        .overflow_scroll()
                        .child(self.layer_controls(cx)),
                )
            })
            .into_any_element()
    }

    fn parts_lock(&self, cx: &Context<Self>) -> HitRegion {
        let locked = self.parts_locked;
        let label = self.app.tr(if locked {
            "Unlock Parts menu"
        } else {
            "Lock Parts menu open"
        });
        let theme = cx.theme();
        HitRegion::new("lock-parts-menu")
            .absolute()
            .size(ui_size(LOCK_TARGET))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .rounded_sm()
            .hover(|button| button.bg(theme.accent))
            .focus_visible(|button| button.border_1().border_color(theme.ring))
            .aria_toggled(if locked {
                Toggled::True
            } else {
                Toggled::False
            })
            .accessibility_label(label.clone())
            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
            .child(
                div()
                    .size(ui_size(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(ui_size(3.))
                    .when(locked, |badge| badge.bg(theme.primary))
                    .child(crate::assets::icon(
                        if locked { "lock" } else { "lock-open" },
                        self.app.settings.icons,
                        if locked {
                            theme.primary_foreground
                        } else {
                            theme.foreground
                        },
                        12.,
                    )),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.parts_locked = !this.parts_locked;
                cx.notify();
            }))
    }

    fn layer_controls(&self, cx: &Context<Self>) -> AnyElement {
        let Some(model) = self.view_model() else {
            return div().into_any_element();
        };
        let mut kinds = BTreeSet::new();
        let player_layout = model.is_player()
            && model.parts.iter().all(|p| {
                kinds.insert(&p.kind)
                    && REGIONS
                        .iter()
                        .any(|r| r.base.0 == p.kind || r.outer.0 == p.kind)
            });
        if player_layout {
            return div()
                .relative()
                .flex()
                .items_start()
                .gap_1()
                .child(self.player_layer(&model, false, cx))
                .child(self.player_layer(&model, true, cx))
                .child(
                    self.parts_lock(cx)
                        .left(relative(0.5))
                        .ml(ui_size(-LOCK_TARGET / 2.))
                        .top(ui_size(-3.)),
                )
                .into_any_element();
        }

        let mut names = BTreeSet::new();
        let mut parts = div()
            .id("model-parts")
            .w(ui_size(168.))
            .pr(ui_size(20.))
            .flex()
            .flex_col()
            .gap_1()
            .max_h(ui_size(220.))
            .overflow_y_scroll();
        for (index, part) in model.parts.iter().enumerate() {
            if names.insert(&part.name) {
                let name = part.name.clone();
                let visible = part.visible ^ self.hidden.contains(&name);
                parts = parts.child(
                    Checkbox::new(("model-part", index))
                        .small()
                        .label(name.clone())
                        .checked(visible)
                        .tooltip(format!(
                            "{} · {}",
                            name,
                            self.app.tr(if visible { "Visible" } else { "Hidden" })
                        ))
                        .on_change(cx.listener(move |this, _, w, cx| {
                            this.act(Action::Part(name.clone()), w, cx)
                        })),
                );
            }
        }
        div()
            .relative()
            .child(parts)
            .child(self.parts_lock(cx).right(ui_size(-5.)).top(ui_size(-5.)))
            .into_any_element()
    }

    fn player_layer(
        &self,
        model: &mcskin_renderer::Model,
        outer: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        const CELL: f32 = 24.;
        let title = self.app.tr(if outer { "Outer" } else { "Base" });
        let mut figure = div().relative().size(ui_size(3. * CELL)).flex_shrink_0();
        let slim = matches!(model.id.as_str(), "Players/Alex" | "Players/Alex (Minimal)");
        for region in &REGIONS {
            let (kind, label) = if outer { region.outer } else { region.base };
            let part = model.parts.iter().find(|part| part.kind == kind);
            let visible = part.is_some_and(|part| part.visible ^ self.hidden.contains(&part.name));
            let [x, y] = region.origin.map(f32::from);
            let [mut left, mut top, mut right, mut bottom] = region.inset.map(f32::from);
            if outer && kind == "Helmet" {
                // The bottom three face rows of the helmet are transparent. Bring its
                // visible lower edge closer to the collar, within the same hit target.
                left -= 1.;
                right -= 1.;
                top += 4.;
                bottom -= 4.;
            }
            if slim {
                match region.base.0 {
                    "RightArm" => left += 3.,
                    "LeftArm" => right += 3.,
                    _ => {}
                }
            }
            let label = self.app.tr(label);
            let state = self.app.tr(if part.is_none() {
                "Unavailable"
            } else if visible {
                "Visible"
            } else {
                "Hidden"
            });
            let description = format!("{label} · {state}");
            let t = cx.theme();
            let shape = div()
                .absolute()
                .left(ui_size(left + 1.))
                .right(ui_size(right + 1.))
                .top(ui_size(top + 1.))
                .bottom(ui_size(bottom + 1.));
            let shape = if outer {
                let outline = match (visible, t.mode.is_dark()) {
                    (true, false) => 0x414141,
                    (false, true) => 0xa0a0a0,
                    _ => 0x616161,
                };
                shape
                    .text_color(rgb(outline))
                    .when(part.is_some(), |shape| {
                        shape.group_hover(kind, |shape| {
                            shape.text_color(rgb(if t.mode.is_dark() {
                                0xe0e0e0
                            } else {
                                0x343434
                            }))
                        })
                    })
                    .child(region.face.armor(kind.starts_with("Left"), visible))
            } else {
                let ink = rgb(if t.mode.is_dark() { 0xb5b5b5 } else { 0x707070 });
                let hover_ink = rgb(if t.mode.is_dark() { 0xe0e0e0 } else { 0x343434 });
                shape
                    .text_color(ink)
                    .when(!visible, |shape| {
                        shape
                            .border_1()
                            .border_dashed()
                            .border_color(t.muted_foreground)
                    })
                    .when(part.is_some(), |shape| {
                        shape.group_hover(kind, |shape| {
                            shape.text_color(hover_ink).border_color(hover_ink)
                        })
                    })
                    .when(visible, |shape| {
                        shape.child(region.face.base(kind.starts_with("Left")))
                    })
            };
            let (hover_fill, focus_ring) = if outer {
                let neutral = if t.mode.is_dark() { white() } else { black() };
                (neutral.opacity(0.12), neutral)
            } else {
                (t.accent, t.ring)
            };
            let piece = HitRegion::new(kind)
                .group(kind)
                .absolute()
                .left(ui_size(x))
                .top(ui_size(y))
                .size(ui_size(CELL))
                .rounded(ui_size(2.))
                .disabled(part.is_none())
                .when(part.is_none(), |piece| piece.opacity(0.32))
                .when(part.is_some(), |piece| piece.cursor_pointer())
                .hover(|piece| piece.bg(hover_fill))
                .focus_visible(|piece| {
                    piece.bg(hover_fill).shadow(vec![BoxShadow {
                        color: focus_ring,
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(2.),
                        inset: false,
                    }])
                })
                .role(Role::CheckBox)
                .aria_toggled(if visible {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .accessibility_label(format!("{title} · {label}"))
                .tooltip(move |w, cx| Tooltip::new(description.clone()).build(w, cx))
                .child(shape)
                .on_click(
                    cx.listener(move |this, _, w, cx| this.act(Action::PartGroup(kind), w, cx)),
                );
            figure = figure.child(piece);
        }
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .child(
                div()
                    .max_w(ui_size(48.))
                    .truncate()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(figure)
            .into_any_element()
    }
}
