//! Sign block models supply the board and posts. The block entity supplies the
//! two independently dyed four-line text planes drawn against those models.
mod text;

use super::{
    Cell, ChunkKind, CornerLight, WorldMesh, WorldQuad, materials::sign_uv, objects::ObjectFaces,
};
use crate::litematic::{BlockState, Litematic, LoadCancellation};
use anyhow::Result;
use glam::{Quat, Vec2, Vec3};
use text::{Glyph, Side, glyph};

struct Board {
    center: Vec3,
    right: Vec3,
    normal: Vec3,
    scale: f32,
    width: i32,
    line_height: i32,
}

impl Board {
    fn from_block(cell: Cell, state: &BlockState, back: bool) -> Option<Self> {
        let name = state.name.strip_prefix("minecraft:")?;
        if !name.ends_with("_sign") && name != "sign" {
            return None;
        }
        let wall = name.contains("wall_");
        let hanging = name.ends_with("hanging_sign");
        let degrees = if wall {
            match state.properties.get("facing").map(String::as_str) {
                Some("west") => 90.,
                Some("north") | None => 180.,
                Some("east") => 270.,
                _ => 0.,
            }
        } else {
            state
                .properties
                .get("rotation")
                .and_then(|s| s.parse::<u8>().ok())
                .map_or(0., |r| f32::from(r % 16) * 22.5)
        };
        let rotation = Quat::from_rotation_y(-degrees.to_radians());
        let front = rotation * Vec3::Z;
        let face = if back { -1. } else { 1. };
        let mut center = Vec3::from_array(cell.map(|v| v as f32)) + Vec3::splat(0.5);
        let (scale, width, line_height) = if hanging {
            center += Vec3::Y * (0.9375 - 0.5 - 0.3125 - 0.32) + front * (face * 0.073);
            (0.0140625, 60, 9)
        } else {
            if wall {
                center -= Vec3::Y * 0.3125 + front * 0.4375;
            }
            center += Vec3::Y / 3. + front * (face * 0.046666667);
            (1. / 96., 90, 10)
        };
        Some(Self {
            center,
            right: face * (rotation * Vec3::X),
            normal: face * front,
            scale,
            width,
            line_height,
        })
    }

    fn draw(
        &self,
        data: &Side,
        cell: Cell,
        ambient: (u8, u8),
        out: &mut ObjectFaces,
    ) -> Result<()> {
        let light = if data.glow { (15, 15) } else { ambient };
        let dark = if data.glow && data.dye == 0 {
            0xf0ebcc
        } else {
            darken(data.dye)
        };
        for line in 0..4 {
            let text = data.line(line, self.width);
            let width = text.iter().map(|c| c.advance()).sum::<i32>();
            let y = (line as i32 - 2) * self.line_height;
            // Draw the outlines first so neighboring glyphs may cover them.
            for outline in [true, false] {
                if outline && !data.glow {
                    continue;
                }
                let mut x = -(width / 2);
                for letter in &text {
                    if let Some(glyph) = glyph(letter.c) {
                        let color = if outline {
                            dark
                        } else {
                            letter
                                .style
                                .color
                                .unwrap_or(if data.glow { data.dye } else { dark })
                        };
                        let ink = Ink {
                            color,
                            outline,
                            italic: letter.style.italic,
                            light,
                        };
                        self.glyph_quad(cell, [x, y], glyph, ink, out)?;
                        if letter.style.bold {
                            self.glyph_quad(cell, [x + 1, y], glyph, ink, out)?;
                        }
                    }
                    x += letter.advance();
                }
            }
        }
        Ok(())
    }

    fn glyph_quad(
        &self,
        cell: Cell,
        pos: [i32; 2],
        glyph: Glyph,
        ink: Ink,
        out: &mut ObjectFaces,
    ) -> Result<()> {
        let width = f32::from(glyph.w) + 2.;
        let height = f32::from(glyph.h) + 2.;
        let local = Vec2::new(
            pos[0] as f32 - 1.,
            (pos[1] + 7 - i32::from(glyph.ascent) - 1) as f32,
        );
        let tex = Vec2::new(
            f32::from(glyph.x) + if ink.outline { width } else { 0. },
            f32::from(glyph.y),
        );
        let corners = [
            Vec2::ZERO,
            Vec2::new(0., height),
            Vec2::new(width, height),
            Vec2::new(width, 0.),
        ];
        let p = corners.map(|corner| {
            let pt = local + corner;
            let italic = if ink.italic {
                (height * 0.5 - corner.y) * 0.25
            } else {
                0.
            };
            self.center + (self.right * (pt.x + italic) - Vec3::Y * pt.y) * self.scale
        });
        let uv = corners
            .map(|v| sign_uv(tex + v.clamp(Vec2::splat(0.001), Vec2::new(width, height) - 0.001)));
        let [_, r, g, b] = ink.color.to_be_bytes();
        let (sky_light, block_light) = ink.light;
        out.push(
            cell,
            WorldQuad {
                p,
                uv,
                normal: self.normal,
                tint: [r, g, b].map(|v| f32::from(v) / 255.),
                // Font vertices carry no directional block-face shading in Java.
                shade: 1.,
                sky_light,
                block_light,
                smooth: [CornerLight::flat(sky_light, block_light); 4],
                translucent: false,
                tiled: false,
            },
        )
    }
}

#[derive(Clone, Copy)]
struct Ink {
    color: u32,
    outline: bool,
    italic: bool,
    light: (u8, u8),
}

fn darken(color: u32) -> u32 {
    let [_, r, g, b] = color.to_be_bytes();
    let [r, g, b] = [r, g, b].map(|v| (f32::from(v) * 0.4) as u8);
    u32::from_be_bytes([0, r, g, b])
}

pub(super) fn append(
    mesh: &mut WorldMesh,
    schematic: &Litematic,
    cancel: &LoadCancellation,
) -> Result<()> {
    let mut faces = ObjectFaces::new(mesh, ChunkKind::Blocks);
    for (cell, id, data) in schematic.block_entities_with_ids() {
        cancel.check()?;
        let state = &schematic.states()[id];
        for back in [false, true] {
            if let Some(side) = Side::read(data, back)
                && let Some(board) = Board::from_block(cell, state, back)
            {
                board.draw(
                    &side,
                    cell,
                    mesh.light_at(board.center.to_array()),
                    &mut faces,
                )?;
            }
        }
    }
    faces.finish(mesh);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use valence_nbt::{List, compound};

    #[test]
    fn decodes_legacy_json_and_structured_text_for_each_side() {
        let messages = List::Compound(vec![compound! {
            "text" => "Hi", "bold" => 1_i8, "extra" => List::Compound(vec![compound! {
                "text" => "!", "color" => "#ff7744"
            }])
        }]);
        let nbt = compound! {
            "front_text" => compound! {"color" => "red", "has_glowing_text" => 1_i8, "messages" => messages},
            "back_text" => compound! {"messages" => List::String(vec!["Back".to_string()]) },
        };
        let side = Side::read(&nbt, false).unwrap();
        let run = side.line(0, 90);
        assert_eq!(run.iter().map(|g| g.c).collect::<String>(), "Hi!");
        assert!(run[0].style.bold && run[2].style.bold);
        assert_eq!(run[2].style.color, Some(0xff7744));
        assert!(side.glow);
        assert_eq!(side.dye, 0xff0000);
        assert_eq!(Side::read(&nbt, true).unwrap().line(0, 90)[0].c, 'B');
        let legacy =
            compound! {"Text1" => r#"{"text":"A","extra":[{"text":"é"}]}"#, "Text2" => "Legacy"};
        assert_eq!(Side::read(&legacy, false).unwrap().line(0, 90)[1].c, 'é');
        assert_eq!(Side::read(&legacy, false).unwrap().line(1, 90)[0].c, 'L');
        assert!(Side::read(&legacy, true).is_none());
    }

    #[test]
    fn sign_fixture_places_distinct_glyphs_on_the_correct_boards() {
        let scene = Litematic::from_bytes(include_bytes!(
            "../../tests/fixtures/scene-details.litematic"
        ))
        .unwrap();
        assert_eq!(scene.entities().len(), 2);
        assert_eq!(scene.block_entities().count(), 3);
        let mut mesh = WorldMesh::from_litematic(&scene).unwrap();
        mesh.chunks.clear();
        append(&mut mesh, &scene, &LoadCancellation::default()).unwrap();
        let quads: Vec<_> = mesh.chunks.iter().flat_map(|c| &c.quads).collect();
        assert!(
            quads
                .iter()
                .any(|q| q.normal.z > 0.99 && q.p[0].x > 4. && q.p[0].x < 5. && q.p[0].z > 2.5)
        );
        assert!(
            quads
                .iter()
                .any(|q| q.normal.z < -0.99 && q.p[0].z < 2.5 && q.tint[1] == 1.)
        );
        assert!(
            quads
                .iter()
                .any(|q| q.p[0].x > 6. && q.p[0].y > 2. && q.block_light == 15)
        );
        assert!(quads.iter().any(|q| q.p[0].x < 3. && q.tint == [0.; 3]));
        let mut state = scene.block([2, 1, 1]).unwrap().clone();
        state.properties.insert("facing".into(), "east".into());
        let east = Board::from_block([2, 1, 1], &state, false).unwrap();
        assert!(east.normal.x > 0.99 && east.center.x < 2.2);
    }
}
