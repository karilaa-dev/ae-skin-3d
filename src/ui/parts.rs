//! The base and outer layer controls mirror the skin's body layout.
use super::{controls::Action, *};
use gpui_kit::component::Disableable;

const BASE: [(&str, &str, &str); 6] = [
    ("Head", "Head", "head"),
    ("RightArm", "Right arm", "right-arm"),
    ("Chest", "Torso", "body"),
    ("LeftArm", "Left arm", "left-arm"),
    ("RightLeg", "Right leg", "right-leg"),
    ("LeftLeg", "Left leg", "left-leg"),
];
const OUTER: [(&str, &str, &str); 6] = [
    ("Helmet", "Hat", "hat"),
    ("RightArmArmor", "Right sleeve", "right-sleeve"),
    ("ChestArmor", "Jacket", "jacket"),
    ("LeftArmArmor", "Left sleeve", "left-sleeve"),
    ("RightLegArmor", "Right trouser layer", "right-trouser"),
    ("LeftLegArmor", "Left trouser layer", "left-trouser"),
];
impl EditorWindow {
    pub(super) fn layer_controls(&self, cx: &Context<Self>) -> AnyElement {
        let Some(model) = self.view_model() else {
            return div().into_any_element();
        };
        let mut row = div()
            .id("visible-parts")
            .overflow_x_scroll()
            .flex_shrink_0()
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border);
        // Humanoid icons have a one-to-one meaning on the standard player models.
        // Mob, block, and custom models expose their own named parts in the same panel.
        let mut kinds = BTreeSet::new();
        let player_layout = model.is_player()
            && model.parts.iter().all(|p| {
                kinds.insert(&p.kind)
                    && BASE
                        .iter()
                        .chain(&OUTER)
                        .any(|(kind, _, _)| *kind == p.kind)
            });
        if !player_layout {
            let mut names = BTreeSet::new();
            let mut buttons = div()
                .id("model-parts")
                .flex()
                .flex_wrap()
                .gap_1()
                .w_full()
                .max_h(ui_size(105.))
                .overflow_y_scroll();
            for (index, part) in model.parts.iter().enumerate() {
                if names.insert(&part.name) {
                    buttons = buttons.child(self.control(
                        ("part", index),
                        &part.name,
                        None,
                        Some(part.visible ^ self.hidden.contains(&part.name)),
                        Action::Part(part.name.clone()),
                        cx,
                    ));
                }
            }
            return row.child(buttons).into_any_element();
        }
        for (title, parts) in [("Base layer", &BASE), ("Outer layer", &OUTER)] {
            let mut group = div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.app.tr(title));
            let mut grid = div().flex().flex_col().items_center();
            for set in [&parts[0..1], &parts[1..4], &parts[4..6]] {
                let mut band = div().flex().items_center();
                for &(kind, label, icon) in set {
                    let part = model.parts.iter().find(|p| p.kind == kind);
                    let visible = part.is_some_and(|p| p.visible ^ self.hidden.contains(&p.name));
                    let button = self
                        .control(
                            icon,
                            label,
                            Some(icon),
                            Some(visible),
                            Action::PartGroup(kind),
                            cx,
                        )
                        .min_w_0()
                        .p_0()
                        .w(ui_size(23.))
                        .h(ui_size(19.))
                        .when(part.is_none(), |button| {
                            button.disabled(true).cursor_default().opacity(0.45)
                        });
                    band = band.child(button);
                }
                grid = grid.child(band);
            }
            group = group.child(grid);
            row = row.child(group);
        }
        row.into_any_element()
    }
}
