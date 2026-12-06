//! Temporary first-person movement through a schematic. Simulation uses blocks
//! per 20 Hz tick; the render camera interpolates between completed ticks.
use crate::WorldMesh;
use glam::{DVec2, DVec3, Vec2};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(50);
const GRAVITY: f64 = 0.08;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WalkInput {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub sprint: bool,
    pub jump: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkView {
    pub feet: [f64; 3],
    /// Java camera angles in radians. Zero faces south and positive pitch looks down.
    pub yaw: f32,
    pub pitch: f32,
    pub fov_multiplier: f32,
}

#[derive(Debug)]
pub struct WalkController {
    entry: DVec3,
    feet: DVec3,
    previous: DVec3,
    velocity: DVec3,
    look: Vec2,
    accumulated: Duration,
    grounded: bool,
    sprinting: bool,
    forward_held: bool,
    sprint_window: u8,
    jump_delay: u8,
    pending_jump: bool,
    fov: f32,
    previous_fov: f32,
    void_level: Option<f64>,
}

impl WalkController {
    pub fn new(feet: [f64; 3], yaw: f32, pitch: f32) -> Self {
        let feet = DVec3::from_array(feet);
        Self {
            entry: feet,
            feet,
            previous: feet,
            velocity: DVec3::ZERO,
            look: Vec2::new(
                yaw,
                pitch.clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2),
            ),
            accumulated: Duration::ZERO,
            grounded: false,
            sprinting: false,
            forward_held: false,
            sprint_window: 0,
            jump_delay: 0,
            pending_jump: false,
            fov: 1.,
            previous_fov: 1.,
            void_level: None,
        }
    }

    pub fn look_drag(&mut self, dx: f32, dy: f32) {
        crate::scene::turn_head(&mut self.look, dx, dy);
    }

    pub fn view(&self) -> WalkView {
        let alpha = self.accumulated.as_secs_f64() / TICK.as_secs_f64();
        WalkView {
            feet: self.previous.lerp(self.feet, alpha).to_array(),
            yaw: self.look.x,
            pitch: self.look.y,
            fov_multiplier: self.previous_fov + (self.fov - self.previous_fov) * alpha as f32,
        }
    }

    /// Advance a frame without coupling walking speed or collision to the GPU
    /// frame rate. Like Minecraft.runTick, run at most ten catch-up ticks.
    pub fn advance(&mut self, elapsed: Duration, mut input: WalkInput, mesh: &WorldMesh) {
        if self.void_level.is_none() {
            let bottom = mesh
                .chunks
                .iter()
                .map(|chunk| f64::from(chunk.min.y))
                .reduce(f64::min)
                .unwrap_or(self.entry.y);
            self.void_level = Some(bottom - 64.);
            self.grounded = mesh
                .move_player(self.feet.to_array(), [0., -1e-5, 0.], false, 0.)
                .grounded;
            if self.grounded {
                self.velocity.y = -GRAVITY * 0.98;
            }
        }
        self.accumulated += elapsed.min(TICK * 10);
        self.pending_jump |= input.jump;
        let held_jump = input.jump;
        while self.accumulated >= TICK {
            self.accumulated -= TICK;
            input.jump = held_jump || self.pending_jump;
            self.pending_jump = false;
            self.tick(input, mesh);
        }
    }

    fn tick(&mut self, input: WalkInput, mesh: &WorldMesh) {
        self.previous = self.feet;
        self.previous_fov = self.fov;
        // LivingEntity.aiStep filters tiny residual motion and repeats held jumps.
        if self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z < 9e-6 {
            self.velocity.x = 0.;
            self.velocity.z = 0.;
        }
        if self.velocity.y.abs() < 0.003 {
            self.velocity.y = 0.;
        }
        self.jump_delay = self.jump_delay.saturating_sub(1);
        self.sprint_window = self.sprint_window.saturating_sub(1);
        let forward = input.forward && !input.back;
        if forward && !self.forward_held && self.grounded {
            if self.sprint_window > 0 {
                self.sprinting = true;
            } else {
                self.sprint_window = 7;
            }
        }
        self.forward_held = forward;
        self.sprinting = forward && (self.sprinting || input.sprint);
        let (sin, cos) = f64::from(self.look.x).sin_cos();
        if !input.jump {
            self.jump_delay = 0;
        } else if self.grounded && self.jump_delay == 0 {
            self.velocity.y = self.velocity.y.max(0.42);
            self.jump_delay = 10;
            if self.sprinting {
                self.velocity += DVec3::new(-sin, 0., cos) * 0.2;
            }
        }
        let friction = if self.grounded {
            mesh.player_friction(self.feet.to_array())
        } else {
            1.
        };
        let mut acceleration = if self.grounded {
            // LivingEntity.getFrictionInfluencedSpeed in Java 26.3.
            0.1 * if friction > 0.6 {
                0.216 / friction.powi(3)
            } else {
                1.
            }
        } else {
            0.02
        };
        if self.sprinting {
            acceleration *= 1.3;
        }
        // KeyboardInput.normalized + LocalPlayer.modifyInput: a single key has
        // 0.98 magnitude; the square-movement correction caps diagonals at 1.
        let wish = DVec2::new(
            f64::from(i8::from(input.left) - i8::from(input.right)),
            f64::from(i8::from(input.forward) - i8::from(input.back)),
        );
        let wish = (wish * 0.98).clamp_length_max(1.);
        let direction = DVec2::new(wish.x * cos - wish.y * sin, wish.y * cos + wish.x * sin);
        self.velocity.x += direction.x * acceleration;
        self.velocity.z += direction.y * acceleration;

        let movement = mesh.move_player(
            self.feet.to_array(),
            self.velocity.to_array(),
            self.grounded,
            0.6,
        );
        self.feet = DVec3::from_array(movement.feet);
        self.grounded = movement.grounded;
        for (component, blocked) in movement.blocked.into_iter().enumerate() {
            if blocked {
                self.velocity[component] = 0.;
            }
        }
        if self.sprinting && (movement.blocked[0] || movement.blocked[2]) {
            // LocalPlayer.isHorizontalCollisionMinor allows sprinting past
            // a grazing wall when the actual path differs by less than 8°.
            let [dx, _, dz] = movement.displacement;
            let actual = DVec2::new(dx, dz);
            self.sprinting = actual.length_squared() >= 1e-5
                && direction.normalize_or_zero().dot(actual.normalize()) > 8_f64.to_radians().cos();
        }
        self.velocity.x *= friction * 0.91;
        self.velocity.z *= friction * 0.91;
        self.velocity.y = (self.velocity.y - GRAVITY) * 0.98;
        // AbstractClientPlayer.getFieldOfViewModifier, eased in Camera.tickFov.
        self.fov += ((if self.sprinting { 1.15 } else { 1. }) - self.fov) * 0.5;

        // Schematics have no terrain beyond their borders. Recover a walker
        // who falls 64 blocks below the build, using the same temporary entry.
        if self.void_level.is_some_and(|bottom| self.feet.y < bottom) {
            *self = Self::new(self.entry.to_array(), self.look.x, self.look.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Hand, Model, Options, Scene, litematic::Litematic};
    use glam::Vec3;
    use std::sync::LazyLock;

    static WORLD: LazyLock<WorldMesh> = LazyLock::new(|| {
        let file =
            Litematic::from_bytes(include_bytes!("../tests/fixtures/scene-details.litematic"))
                .unwrap();
        WorldMesh::from_litematic(&file).unwrap()
    });

    fn walking() -> WalkController {
        WalkController::new([1.5, 1., 4.5], -std::f32::consts::FRAC_PI_2, 0.)
    }

    #[test]
    fn walking_and_sprinting_use_java_tick_speeds_at_different_render_rates() {
        for (sprint, speed) in [(false, 0.098), (true, 0.1274)] {
            let input = WalkInput {
                forward: true,
                sprint,
                ..Default::default()
            };
            let mut slow = walking();
            let mut fast = walking();
            for _ in 0..20 {
                slow.advance(TICK, input, &WORLD);
                for _ in 0..5 {
                    fast.advance(TICK / 5, input, &WORLD);
                }
            }
            assert_eq!(slow.view(), fast.view());
            let friction: f64 = 0.6 * 0.91;
            let distance: f64 = (1..=20)
                .map(|n| speed * (1. - friction.powi(n)) / (1. - friction))
                .sum();
            assert!(
                (slow.feet.x - 1.5 - distance).abs() < 1e-5,
                "{:?}",
                slow.feet
            );
            assert!((slow.feet.y - 1.).abs() < 1e-5 && (slow.feet.z - 4.5).abs() < 1e-5);
            assert!((slow.view().fov_multiplier - if sprint { 1.15 } else { 1. }).abs() < 1e-5);
        }
    }

    #[test]
    fn camera_heading_strafing_diagonals_and_sprint_jump_match_java() {
        let start = DVec3::new(3.5, 1., 4.5);
        let step = |input: WalkInput, dx| {
            let mut player = WalkController::new(start.to_array(), 0., 0.);
            player.look_drag(dx, 0.);
            player.advance(TICK, input, &WORLD);
            player.feet - start
        };
        let forward = WalkInput {
            forward: true,
            ..Default::default()
        };
        let right = WalkInput {
            right: true,
            ..Default::default()
        };
        assert!(step(right, 0.).distance(DVec3::NEG_X * 0.098) < 1e-6);
        assert!(step(forward, -600.).distance(DVec3::X * 0.098) < 1e-6);
        let diagonal = step(
            WalkInput {
                left: true,
                ..forward
            },
            0.,
        );
        assert!((diagonal.length() - 0.1).abs() < 1e-6);
        assert!((diagonal.x - diagonal.z).abs() < 1e-6);
        assert!(
            step(
                WalkInput {
                    back: true,
                    ..forward
                },
                0.
            )
            .length()
                < 1e-7
        );
        let sprint_jump = step(
            WalkInput {
                jump: true,
                sprint: true,
                ..forward
            },
            0.,
        );
        assert!(sprint_jump.distance(DVec3::new(0., 0.42, 0.3274)) < 1e-6);
    }

    #[test]
    fn jump_apex_landing_and_falling_off_a_schematic() {
        let mut player = walking();
        player.advance(
            TICK,
            WalkInput {
                jump: true,
                ..Default::default()
            },
            &WORLD,
        );
        assert!((player.feet.y - 1.42).abs() < 1e-5);
        let mut apex = player.feet.y;
        for _ in 0..18 {
            player.advance(TICK, WalkInput::default(), &WORLD);
            apex = apex.max(player.feet.y);
        }
        assert!((apex - 2.2522).abs() < 0.0001);
        assert!(player.grounded && (player.feet.y - 1.).abs() < 1e-5);
        // Walk beyond the imported platform and fall back to its entry point.
        let mut fell = false;
        for _ in 0..180 {
            player.advance(
                TICK,
                WalkInput {
                    forward: true,
                    ..Default::default()
                },
                &WORLD,
            );
            fell |= player.feet.y < -5.;
            if fell && player.feet == player.entry {
                break;
            }
        }
        assert!(fell);
        assert_eq!(player.view().feet, player.entry.to_array());
    }

    #[test]
    fn exploration_has_its_own_eye_heading_and_world_fov() {
        let camera = Camera::default();
        let [yaw, pitch] = camera.first_person_heading([0., 90., 0.]);
        assert!((yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-5 && pitch.abs() < 1e-5);
        let model = Model::builtin("Players/Steve").unwrap();
        let texture = model.default_texture().unwrap();
        let options = Options {
            first_person: Some(Hand::Left),
            ..Default::default()
        };
        let feet = [27., 4., 16.];
        let placed = |cam| {
            Scene::new(&model, &texture, cam, &options).with_player_transform(
                feet,
                [0., 90., 0.],
                None,
            )
        };
        let edit = placed(&camera);
        let size = [440, 280];
        let walker = WalkController::new([5., 1., 3.], 0., 0.);
        let walkcam = camera.with_walk_view(WalkView {
            fov_multiplier: 1.15,
            ..walker.view()
        });
        let walk = placed(&walkcam);
        assert!(walk.player_eye().distance(Vec3::new(5., 2.62, 3.)) < 1e-6);
        assert_eq!(walk.vp(size), edit.vp(size));
        assert!(walk.world_projection(size).y_axis.y < edit.world_projection(size).y_axis.y);
        let forward = walk
            .world_to_clip(size)
            .project_point3(walk.player_eye() + Vec3::Z * 2.);
        assert!(forward.truncate().length() < 1e-5);
        assert_eq!(edit.camera_anchor(), feet);
        assert_eq!(edit.player_eye(), Vec3::new(27., 5.62, 16.));
    }
}
