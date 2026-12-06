//! Objects have their own chunk bounds, and share the block mesh's face budget.
use super::{Cell, WorldChunk, WorldMesh, WorldQuad};
use anyhow::{Result, ensure};
use glam::Vec3;
use std::collections::BTreeMap;

pub(super) struct ObjectFaces {
    chunks: BTreeMap<Cell, WorldChunk>,
    remaining: usize,
    entity: bool,
}

impl ObjectFaces {
    pub(super) fn new(mesh: &WorldMesh, entity: bool) -> Self {
        let used: usize = mesh.chunks.iter().map(|c| c.quads.len()).sum();
        Self {
            chunks: BTreeMap::new(),
            remaining: super::MAX_FACES.saturating_sub(used),
            entity,
        }
    }

    pub(super) fn push(&mut self, cell: Cell, face: WorldQuad) -> Result<()> {
        ensure!(
            self.remaining > 0,
            "Schematic exceeds the limit of 320,000 visible faces"
        );
        self.remaining -= 1;
        let chunk = self
            .chunks
            .entry(cell.map(|v| v.div_euclid(16)))
            .or_insert_with(|| WorldChunk {
                min: Vec3::splat(f32::INFINITY),
                max: Vec3::splat(f32::NEG_INFINITY),
                is_entity: self.entity,
                quads: Vec::new(),
            });
        for p in face.p {
            chunk.min = chunk.min.min(p);
            chunk.max = chunk.max.max(p);
        }
        chunk.quads.push(face);
        Ok(())
    }

    pub(super) fn remaining(&self) -> usize {
        self.remaining
    }

    pub(super) fn finish(self, mesh: &mut WorldMesh) {
        mesh.chunks.extend(self.chunks.into_values());
    }
}
