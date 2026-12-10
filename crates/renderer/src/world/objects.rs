//! Objects have their own chunk bounds, and share the block mesh's face budget.
use super::{Cell, ChunkKind, WorldChunk, WorldMesh, WorldQuad};
use anyhow::{Result, ensure};
use glam::Vec3;
use std::collections::BTreeMap;

pub(super) struct ObjectFaces {
    chunks: BTreeMap<(ChunkKind, Cell), WorldChunk>,
    remaining: usize,
    kind: ChunkKind,
}

impl ObjectFaces {
    pub(super) fn new(mesh: &WorldMesh, kind: ChunkKind) -> Self {
        let used: usize = mesh.chunks.iter().map(|c| c.quads.len()).sum();
        Self {
            chunks: BTreeMap::new(),
            remaining: super::MAX_FACES.saturating_sub(used),
            kind,
        }
    }

    pub(super) fn set_kind(&mut self, kind: ChunkKind) {
        self.kind = kind;
    }

    pub(super) fn push(&mut self, cell: Cell, face: WorldQuad) -> Result<()> {
        ensure!(
            self.remaining > 0,
            "Schematic exceeds the limit of {} visible faces",
            super::MAX_FACES
        );
        self.remaining -= 1;
        let kind = self.kind;
        let chunk = self
            .chunks
            .entry((kind, cell.map(|v| v.div_euclid(16))))
            .or_insert_with(|| WorldChunk {
                min: Vec3::splat(f32::INFINITY),
                max: Vec3::splat(f32::NEG_INFINITY),
                kind,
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
