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
        let model = self.view_model();
        let mut row = div()
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border);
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
                    let matches = model
                        .iter()
                        .flat_map(|m| m.parts.iter())
                        .filter(|p| p.kind == kind)
                        .collect::<Vec<_>>();
                    let visible = matches
                        .iter()
                        .any(|part| part.visible ^ self.hidden.contains(&part.name));
                    let button = self
                        .control(
                            icon,
                            label,
                            Some(icon),
                            visible,
                            Action::PartGroup(kind),
                            cx,
                        )
                        .w(px(23.))
                        .h(px(19.))
                        .disabled(matches.is_empty());
                    band = band.child(button);
                }
                grid = grid.child(band);
            }
            group = group.child(grid);
            row = row.child(group);
        }
        row.child(self.control(
            "mesh-list",
            "Meshes…",
            None,
            false,
            Action::Menu(Menu::Parts),
            cx,
        ))
        .into_any_element()
    }
}
