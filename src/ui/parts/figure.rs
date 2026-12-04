//! Front-facing figures for the base and outer player-layer controls.
use super::*;
use image::GrayAlphaImage;
use std::sync::OnceLock;

pub(super) struct Face {
    armor_uv: [u32; 2],
    size: [i32; 2],
    // Negative-space marks in the same pixel grid as the model's front face.
    marks: &'static [[i32; 4]], // left, top, right, bottom
}

pub(super) const HEAD: Face = Face {
    armor_uv: [8, 8],
    size: [8, 8],
    // Stepped hairline, square eyes and mouth.
    marks: &[
        [1, 1, 4, 2],
        [4, 2, 7, 3],
        [1, 4, 3, 5],
        [5, 4, 7, 5],
        [3, 6, 5, 7],
    ],
};
pub(super) const TORSO: Face = Face {
    armor_uv: [20, 20],
    size: [8, 12],
    // Shirt collar and the offset hem of Steve's shirt.
    marks: &[
        [2, 0, 3, 1],
        [5, 0, 6, 1],
        [3, 1, 5, 2],
        [1, 9, 5, 10],
        [5, 10, 7, 11],
    ],
};
pub(super) const ARM: Face = Face {
    armor_uv: [44, 20],
    size: [4, 12],
    marks: &[[0, 4, 3, 5]],
};
pub(super) const LEG: Face = Face {
    armor_uv: [4, 20],
    size: [4, 12],
    marks: &[[1, 10, 4, 11]],
};

#[derive(Clone, Copy, PartialEq)]
enum ArmorLayer {
    Inner,
    Outer,
}

fn iron_layers() -> &'static [GrayAlphaImage; 2] {
    static MASKS: OnceLock<[GrayAlphaImage; 2]> = OnceLock::new();
    MASKS.get_or_init(|| {
        // The belt and leggings fit underneath the chestplate and boots.
        [
            include_bytes!("../../../assets/armor/iron_layer_2.png").as_slice(),
            include_bytes!("../../../assets/armor/iron_layer_1.png").as_slice(),
        ]
        .map(|png| {
            image::load_from_memory(png)
                .expect("embedded iron armor")
                .into_luma_alpha8()
        })
    })
}

impl Face {
    fn grid(&self, bounds: Bounds<Pixels>, scale: f32) -> impl Fn(i32, i32) -> Point<Pixels> {
        let [width, height] = self.size;
        let align = move |p: Pixels| (p * scale).round() / scale;
        move |x, y| {
            point(
                align(bounds.left() + bounds.size.width * (x as f32 / width as f32)),
                align(bounds.top() + bounds.size.height * (y as f32 / height as f32)),
            )
        }
    }

    pub(super) fn base(&'static self, mirrored: bool) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let [width, height] = self.size;
                let grid = self.grid(bounds, window.scale_factor());
                let mut shape = PathBuilder::fill();
                shape.add_polygon(
                    &[
                        grid(0, 0),
                        grid(width, 0),
                        grid(width, height),
                        grid(0, height),
                    ],
                    true,
                );
                for &[left, top, right, bottom] in self.marks {
                    let (left, right) = if mirrored {
                        (width - right, width - left)
                    } else {
                        (left, right)
                    };
                    // Opposite winding cuts the line out of the single-color figure.
                    shape.add_polygon(
                        &[
                            grid(left, top),
                            grid(left, bottom),
                            grid(right, bottom),
                            grid(right, top),
                        ],
                        true,
                    );
                }
                if let Ok(shape) = shape.build() {
                    window.paint_path(shape, window.text_style().color);
                }
            },
        )
        .size_full()
    }

    pub(super) fn armor(&'static self, mirrored: bool, visible: bool) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let [width, height] = self.size;
                let [inner, shell] = iron_layers();
                let mask = |x: i32, y: i32| {
                    if !(0..width).contains(&x) || !(0..height).contains(&y) {
                        return None;
                    }
                    let x = self.armor_uv[0] + (if mirrored { width - 1 - x } else { x }) as u32;
                    let y = self.armor_uv[1] + y as u32;
                    if shell.get_pixel(x, y)[1] > 0 {
                        Some(ArmorLayer::Outer)
                    } else if inner.get_pixel(x, y)[1] > 0 {
                        Some(ArmorLayer::Inner)
                    } else {
                        None
                    }
                };
                let tone = rgb(if cx.theme().mode.is_dark() {
                    0xc9c9c9
                } else {
                    0x626262
                });
                let scale = window.scale_factor();
                let grid = self.grid(bounds, scale);
                // The inner armor mesh is narrower than the raised shell in game.
                let mut under = bounds;
                let inset = bounds.size.width / 12.;
                under.origin.x += inset;
                under.size.width -= inset * 2.;
                let under_grid = self.grid(under, scale);
                let mut outline = PathBuilder::stroke(window.rem_size() / 16.);
                for y in 0..height {
                    for x in 0..width {
                        let Some(layer) = mask(x, y) else { continue };
                        let tile = if layer == ArmorLayer::Outer {
                            Bounds::from_corners(grid(x, y), grid(x + 1, y + 1))
                        } else {
                            Bounds::from_corners(under_grid(x, y), under_grid(x + 1, y + 1))
                        };
                        if visible {
                            window.paint_quad(fill(tile, tone));
                        } else if (x + y) % 2 != 0 {
                            continue;
                        }
                        for (neighbor, from, to) in [
                            ((x - 1, y), tile.origin, tile.bottom_left()),
                            ((x + 1, y), tile.top_right(), tile.bottom_right()),
                            ((x, y - 1), tile.origin, tile.top_right()),
                            ((x, y + 1), tile.bottom_left(), tile.bottom_right()),
                        ] {
                            let adjacent = mask(neighbor.0, neighbor.1);
                            if adjacent.is_none()
                                || (layer == ArmorLayer::Outer
                                    && adjacent == Some(ArmorLayer::Inner))
                            {
                                outline.move_to(from);
                                outline.line_to(to);
                            }
                        }
                    }
                }
                if let Ok(path) = outline.build() {
                    window.paint_path(path, window.text_style().color);
                }
            },
        )
        .size_full()
    }
}
