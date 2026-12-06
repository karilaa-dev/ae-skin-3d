use super::*;

pub(in crate::ui) const PLACEMENT_TOOLS: [(&str, &str, PlacementTool); 3] = [
    ("surface", "Surface", PlacementTool::Surface),
    ("move-axis", "Move", PlacementTool::Move),
    ("rotate-axis", "Rotate", PlacementTool::Rotate),
];

fn placement_hint(tool: PlacementTool) -> &'static str {
    match tool {
        PlacementTool::Surface => "Click a surface to place the skin",
        PlacementTool::Move => "Drag an axis to move the skin",
        PlacementTool::Rotate => "Drag a ring to rotate the skin",
    }
}

impl EditorWindow {
    pub(in crate::ui) fn placement_controls(
        &self,
        active: PlacementTool,
        room: f32,
        show_hint: bool,
        cx: &Context<Self>,
    ) -> Div {
        let labels = room >= 420.;
        let navigation = self
            .app
            .tr("Right-drag to orbit, middle-drag to pan, scroll to zoom");
        let tools =
            chrome::segmented(false, cx).children(PLACEMENT_TOOLS.map(|(icon, label, tool)| {
                let label = SharedString::from(self.app.tr(label));
                let mut help = self.app.tr(placement_hint(tool)).to_string();
                if tool != PlacementTool::Surface {
                    help.push('\n');
                    help.push_str(&self.app.tr("Shift-drag a handle for finer control"));
                }
                help.push('\n');
                help.push_str(&navigation);
                chrome::segment(icon, active == tool, false, false, cx)
                    .accessibility_label(label.clone())
                    .tooltip(chrome::tip(help.into()))
                    .child(self.glyph(icon, cx.theme().foreground, LABEL_ICON))
                    .map(|b| {
                        if labels {
                            b.child(label)
                        } else {
                            b.w(ui_size(ICON_BUTTON)).px_0()
                        }
                    })
                    .on_click(self.on_action(Action::Place(tool), cx))
            }));
        let done = self.app.tr("Done");
        div()
            .flex()
            .flex_wrap()
            .max_w_full()
            .items_center()
            .gap_2()
            .child(tools)
            .child(
                chrome::button("finish-scene-placement", Look::Outline, false, false, cx)
                    .accessibility_label(done.clone())
                    .child(self.glyph("check", cx.theme().foreground, LABEL_ICON))
                    .child(done)
                    .on_click(self.on_action(Action::FinishPlacement, cx)),
            )
            .when(show_hint && room >= 640., |row| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(self.app.tr(placement_hint(active))),
                )
            })
    }
}
