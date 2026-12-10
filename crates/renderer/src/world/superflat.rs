//! The default Minecraft superflat preset, with its surface at the editor's Y=0.
use super::{
    BlockState, ChunkKind, CornerLight, LIBRARY, Material, SceneLight, WorldChunk, WorldMesh,
    WorldQuad,
};
use glam::Vec3;

// The orbit camera's far clip is 160 blocks. Extend well beyond it in every
// direction so zooming and panning keep an uninterrupted, fogged horizon.
const RADIUS: f32 = 4096.0;
const BOTTOM: f32 = -4.0;

impl WorldMesh {
    pub fn superflat() -> Self {
        let mut quads = Vec::new();
        for (name, bottom, height) in [
            ("bedrock", BOTTOM, 1.0),
            ("dirt", -3.0, 2.0),
            ("grass_block", -1.0, 1.0),
        ] {
            let mut state = BlockState {
                name: format!("minecraft:{name}"),
                properties: Default::default(),
            };
            if name == "grass_block" {
                state.properties.insert("snowy".into(), "false".into());
            }
            let material = Material::new(&state);
            let origin = Vec3::new(-RADIUS, bottom, -RADIUS);
            let scale = Vec3::new(2.0 * RADIUS, height, 2.0 * RADIUS);
            for variants in &material.choices {
                let model = &LIBRARY.models[variants[0].0];
                for face in &model.faces {
                    if (face.normal.y < 0.0 && bottom != BOTTOM)
                        || (face.normal.y > 0.0 && name != "grass_block")
                    {
                        continue;
                    }
                    quads.push(WorldQuad {
                        p: face.p.map(|v| origin + v * scale),
                        uv: face.uv,
                        normal: face.normal,
                        tint: if face.tinted { material.tint } else { [1.; 3] },
                        sky_light: if face.normal.y < 0.0 { 0 } else { 15 },
                        shade: WorldQuad::directional_shade(face.normal),
                        smooth: [CornerLight::flat(if face.normal.y < 0.0 { 0 } else { 15 }, 0); 4],
                        block_light: 0,
                        translucent: false,
                        tiled: true,
                    });
                }
            }
        }
        Self {
            chunks: vec![WorldChunk {
                kind: ChunkKind::Blocks,
                min: Vec3::new(-RADIUS, BOTTOM, -RADIUS),
                max: Vec3::new(RADIUS, 0., RADIUS),
                quads,
            }],
            light: SceneLight::Superflat,
            collision: super::collision::CollisionSpace::superflat(RADIUS.into(), BOTTOM.into()),
            spawn: [0.5, 0., 0.5],
        }
    }
}

pub(super) fn light_at([x, y, z]: [f32; 3]) -> (u8, u8) {
    let edge = x
        .floor()
        .max(z.floor())
        .max(-x.floor() - 1.)
        .max(-z.floor() - 1.);
    let sky = if edge >= RADIUS || y >= 0. {
        15
    } else if y >= BOTTOM {
        0
    } else {
        (15. - (RADIUS - edge)).clamp(0., 15.) as u8
    };
    (sky, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_grass_covers_default_layers_without_internal_faces() {
        let world = WorldMesh::superflat();
        assert_eq!(world.spawn(), [0.5, 0., 0.5]);
        let quads = &world.chunks[0].quads;
        let tops: Vec<_> = quads.iter().filter(|face| face.normal == Vec3::Y).collect();
        assert_eq!(tops.len(), 1);
        assert!(tops[0].p.iter().all(|p| p.y == 0.));
        assert!(tops[0].tiled && tops[0].tint[1] > tops[0].tint[0]);
        assert!(quads.len() < 32);
        for (bottom, height) in [(BOTTOM, 1.), (-3., 2.), (-1., 1.)] {
            assert!(
                quads.iter().any(|q| q.normal == Vec3::X
                    && q.p[0].y == bottom + height
                    && q.p[1].y == bottom)
            );
        }
        assert_eq!(world.light_at([0.5, 0., 0.5]), (15, 0));
        assert_eq!(world.light_at([0.5, -1.5, 0.5]), (0, 0));
    }
    #[test]
    #[ignore = "requires a graphics adapter"]
    fn merged_ground_retains_its_grass_texture() {
        use crate::{Camera, Model, Options, Renderer, Scene};
        use std::collections::HashSet;
        use std::sync::Arc;

        let mesh = Arc::new(WorldMesh::superflat());
        let model = Model::builtin("Players/Steve").unwrap();
        let texture = model.default_texture().unwrap();
        let camera = Camera::default();
        let options = Options::default();
        let scene = Scene::new(&model, &texture, &camera, &options).with_world(
            &mesh,
            mesh.spawn(),
            6000,
            true,
        );
        let mut renderer = pollster::block_on(Renderer::new()).unwrap();
        let frame = renderer.render(&scene, [192, 192]).unwrap();
        let grass: HashSet<_> = (0..192)
            .map(|x| frame.get_pixel(x, 180).0)
            .filter(|[r, g, b, _]| *g > 60 && g > r && g > b)
            .collect();
        assert!(
            grass.len() >= 8,
            "noon ground should show distinct, lit green grass texels"
        );
    }
}
