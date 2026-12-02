//! Visible parts are laid out as the front of the player, with the player's right on the left.
use super::{controls::Action, *};
use gpui_kit::{
    base::Button as HitRegion,
    component::{Disableable, Sizable, checkbox::Checkbox, popover::Popover, tooltip::Tooltip},
};

struct Region {
    base: (&'static str, &'static str),
    outer: (&'static str, &'static str),
    // Each cell has a 24 × 24 target. The artwork within it follows the silhouette.
    origin: [u8; 2],
    inset: [u8; 4], // left, top, right, bottom
}

const LOCK_TARGET: f32 = 24.;

const REGIONS: [Region; 6] = [
    Region {
        base: ("Head", "Head"),
        outer: ("Helmet", "Hat"),
        origin: [24, 0],
        inset: [2, 4, 2, 0],
    },
    Region {
        base: ("RightArm", "Right arm"),
        outer: ("RightArmArmor", "Right sleeve"),
        origin: [0, 24],
        inset: [12, 0, 0, 0],
    },
    Region {
        base: ("Chest", "Torso"),
        outer: ("ChestArmor", "Jacket"),
        origin: [24, 24],
        inset: [0, 0, 0, 0],
    },
    Region {
        base: ("LeftArm", "Left arm"),
        outer: ("LeftArmArmor", "Left sleeve"),
        origin: [48, 24],
        inset: [0, 0, 12, 0],
    },
    Region {
        base: ("RightLeg", "Right leg"),
        outer: ("RightLegArmor", "Right trouser layer"),
        origin: [12, 48],
        inset: [12, 0, 0, 0],
    },
    Region {
        base: ("LeftLeg", "Left leg"),
        outer: ("LeftLegArmor", "Left trouser layer"),
        origin: [36, 48],
        inset: [0, 0, 12, 0],
    },
];

impl EditorWindow {
    pub(super) fn parts_picker(&self, modal_open: bool, cx: &Context<Self>) -> AnyElement {
        let disabled = self.action_disabled(&Action::PartPanel);
        let open = self.layers_open && !disabled && !modal_open;
        let label = self.app.tr("Visible parts");
        let trigger = choice_button("part-vis", open)
            .small()
            .compact()
            .disabled(disabled)
            .when(!disabled, |button| button.cursor_pointer())
            .aria_expanded(open)
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(crate::assets::icon(
                "parts",
                self.app.settings.icons,
                if disabled {
                    cx.theme().muted_foreground
                } else if open {
                    cx.theme().primary_foreground
                } else {
                    cx.theme().foreground
                },
                16.,
            ));
        if disabled {
            return trigger.into_any_element();
        }
        Popover::new("visible-parts-popover")
            .open(open)
            .overlay_closable(!self.parts_locked)
            .track_focus(&self.parts_focus)
            .p_2()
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
                        .track_focus(&self.parts_focus)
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
            let [mut left, top, mut right, bottom] = region.inset.map(f32::from);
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
                .bottom(ui_size(bottom + 1.))
                .rounded(ui_size(1.5))
                .border_1()
                .border_color(if visible {
                    t.primary
                } else {
                    t.muted_foreground
                })
                .bg(if visible { t.primary } else { t.background })
                .when(!visible, |shape| shape.border_dashed())
                .when(part.is_some(), |shape| {
                    shape.group_hover(kind, |s| {
                        s.border_color(t.foreground).bg(if visible {
                            t.primary_hover
                        } else {
                            t.accent
                        })
                    })
                })
                .when(visible && kind == "Head", |shape| {
                    let eye = || div().w(ui_size(3.)).h(ui_size(2.)).bg(t.primary_foreground);
                    shape
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(ui_size(5.))
                        .child(eye())
                        .child(eye())
                });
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
                .hover(|piece| piece.bg(t.accent))
                .focus_visible(|piece| {
                    piece.bg(t.accent).shadow(vec![BoxShadow {
                        color: t.ring,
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
