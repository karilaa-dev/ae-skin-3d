//! Temporary first-person movement through a schematic. Simulation uses blocks
//! per 20 Hz tick; the render camera interpolates between completed ticks.
use crate::WorldMesh;
use glam::{DVec2, DVec3, Vec2};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(50);
const GRAVITY: f64 = 0.08;
const STEP_HEIGHT: f64 = 0.6;
const FLIGHT_SPEED: f64 = 0.05;

// Avatar.POSES in Java 26.3. The collision box changes immediately, while
// Camera.tick eases the visible eye height toward the new pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WalkPose {
    Standing,
    Crouching,
}

impl WalkPose {
    pub(crate) fn height(self) -> f64 {
        match self {
            Self::Standing => 1.8,
            Self::Crouching => 1.5,
        }
    }

    fn eye_height(self) -> f32 {
        match self {
            Self::Standing => 1.62,
            Self::Crouching => 1.27,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WalkInput {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub sprint: bool,
    pub jump: bool,
    pub crouch: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkView {
    pub feet: [f64; 3],
    /// Java camera angles in radians. Zero faces south and positive pitch looks down.
    pub yaw: f32,
    pub pitch: f32,
    pub fov_multiplier: f32,
    pub eye_height: f32,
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
    flying: bool,
    pose: WalkPose,
    fall_distance: f64,
    eye_height: f32,
    previous_eye_height: f32,
    sprinting: bool,
    forward_held: bool,
    sprint_window: u8,
    jump_delay: u8,
    pending_jump: bool,
    flight_window: u8,
    toggle_flight: bool,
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
            flying: false,
            pose: WalkPose::Standing,
            fall_distance: 0.,
            eye_height: WalkPose::Standing.eye_height(),
            previous_eye_height: WalkPose::Standing.eye_height(),
            sprinting: false,
            forward_held: false,
            sprint_window: 0,
            jump_delay: 0,
            pending_jump: false,
            flight_window: 0,
            toggle_flight: false,
            fov: 1.,
            previous_fov: 1.,
            void_level: None,
        }
    }

    pub fn look_drag(&mut self, dx: f32, dy: f32) {
        crate::scene::turn_head(&mut self.look, dx, dy);
    }

    /// A fresh Space-down edge from the native input stream. Record it even
    /// when the key is released before the next 20 Hz physics tick.
    pub fn press_jump(&mut self) {
        self.pending_jump = true;
        if self.flight_window > 0 {
            self.toggle_flight = !self.toggle_flight;
            self.flight_window = 0;
        } else {
            self.flight_window = 7;
        }
    }

    pub fn view(&self) -> WalkView {
        let alpha = self.accumulated.as_secs_f64() / TICK.as_secs_f64();
        WalkView {
            feet: self.previous.lerp(self.feet, alpha).to_array(),
            yaw: self.look.x,
            pitch: self.look.y,
            eye_height: self.previous_eye_height
                + (self.eye_height - self.previous_eye_height) * alpha as f32,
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
            if !mesh.can_stand_at(self.feet.to_array()) {
                self.pose = WalkPose::Crouching;
                self.eye_height = self.pose.eye_height();
                self.previous_eye_height = self.eye_height;
            }
            self.grounded = mesh
                .move_player_in_pose(self.feet.to_array(), [0., -1e-5, 0.], false, 0., self.pose)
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

    fn update_pose(&mut self, shift: bool, mesh: &WorldMesh) {
        // A released Shift cannot expand the player's box through a ceiling.
        self.pose = if (!self.flying && shift)
            || (self.pose == WalkPose::Crouching && !mesh.can_stand_at(self.feet.to_array()))
        {
            WalkPose::Crouching
        } else {
            WalkPose::Standing
        };
        self.eye_height += (self.pose.eye_height() - self.eye_height) * 0.5;
    }

    fn update_sprint(&mut self, input: WalkInput, sneaking: bool) {
        self.sprint_window = if input.crouch {
            0
        } else {
            self.sprint_window.saturating_sub(1)
        };
        let forward = input.forward && !input.back;
        if forward && !self.forward_held && !sneaking && (self.grounded || self.flying) {
            if self.sprint_window > 0 {
                self.sprinting = true;
            } else {
                self.sprint_window = 7;
            }
        }
        self.forward_held = forward;
        self.sprinting = forward && (self.sprinting || (input.sprint && !sneaking));
    }

    fn acceleration(&self, friction: f64) -> f64 {
        if self.grounded {
            // LivingEntity.getFrictionInfluencedSpeed on the ground.
            let speed = if self.sprinting { 0.13 } else { 0.1 };
            speed
                * if friction > 0.6 {
                    0.216 / friction.powi(3)
                } else {
                    1.
                }
        } else if self.flying {
            // Player.getFlyingSpeed doubles horizontal acceleration in sprint flight.
            FLIGHT_SPEED * if self.sprinting { 2. } else { 1. }
        } else if self.sprinting {
            0.026
        } else {
            0.02
        }
    }

    fn tick(&mut self, input: WalkInput, mesh: &WorldMesh) {
        self.previous = self.feet;
        self.previous_fov = self.fov;
        self.previous_eye_height = self.eye_height;
        let toggled = std::mem::take(&mut self.toggle_flight);
        if toggled {
            self.flying = !self.flying;
        }
        self.flight_window = self.flight_window.saturating_sub(1);
        self.update_pose(input.crouch, mesh);
        let sneaking = self.pose == WalkPose::Crouching && !self.flying;
        // LivingEntity.aiStep filters tiny residual motion and repeats held jumps.
        if self.velocity.x * self.velocity.x + self.velocity.z * self.velocity.z < 9e-6 {
            self.velocity.x = 0.;
            self.velocity.z = 0.;
        }
        if self.velocity.y.abs() < 0.003 {
            self.velocity.y = 0.;
        }
        self.jump_delay = self.jump_delay.saturating_sub(1);
        self.update_sprint(input, sneaking);
        let (sin, cos) = f64::from(self.look.x).sin_cos();
        if !input.jump {
            self.jump_delay = 0;
        }
        if self.grounded
            && ((self.flying && toggled) || (!self.flying && input.jump && self.jump_delay == 0))
        {
            self.velocity.y = self.velocity.y.max(0.42);
            self.jump_delay = 10;
            if self.sprinting {
                self.velocity += DVec3::new(-sin, 0., cos) * 0.2;
            }
        }
        if self.flying {
            let vertical = f64::from(i8::from(input.jump) - i8::from(input.crouch));
            self.velocity.y += vertical * 3. * FLIGHT_SPEED;
        }
        let friction = if self.grounded {
            mesh.player_friction(self.feet.to_array())
        } else {
            1.
        };
        let acceleration = self.acceleration(friction);
        // KeyboardInput.normalized + LocalPlayer.modifyInput: a single key has
        // 0.98 magnitude; the square-movement correction caps diagonals at 1.
        let wish = DVec2::new(
            f64::from(i8::from(input.left) - i8::from(input.right)),
            f64::from(i8::from(input.forward) - i8::from(input.back)),
        );
        let input_scale = if sneaking { 0.98 * 0.3 } else { 0.98 };
        let wish = (wish * input_scale).clamp_length_max(1.);
        let direction = DVec2::new(wish.x * cos - wish.y * sin, wish.y * cos + wish.x * sin);
        self.velocity.x += direction.x * acceleration;
        self.velocity.z += direction.y * acceleration;

        let delta = if input.crouch && !self.flying {
            mesh.sneak_delta(
                self.feet,
                self.velocity,
                self.grounded,
                self.fall_distance,
                STEP_HEIGHT,
            )
        } else {
            self.velocity
        };
        let movement = mesh.move_player_in_pose(
            self.feet.to_array(),
            delta.to_array(),
            self.grounded,
            STEP_HEIGHT,
            self.pose,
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
        if self.flying {
            // Player.travel restores the pre-collision vertical velocity at
            // 60%, even when a ceiling clipped this tick's displacement.
            self.velocity.y = delta.y * 0.6;
            self.flying = !self.grounded;
        } else {
            self.velocity.y = (self.velocity.y - GRAVITY) * 0.98;
        }
        if self.grounded || self.flying {
            self.fall_distance = 0.;
        } else {
            self.fall_distance += (-movement.displacement[1]).max(0.);
        }
        // AbstractClientPlayer.getFieldOfViewModifier, eased in Camera.tickFov.
        let target_fov =
            (if self.sprinting { 1.15 } else { 1. }) * if self.flying { 1.1 } else { 1. };
        self.fov += (target_fov - self.fov) * 0.5;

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
    fn short_jump_taps_toggle_flight_only_within_the_seven_tick_window() {
        let idle = WalkInput::default();
        let mut player = walking();
        player.press_jump();
        player.advance(TICK, idle, &WORLD);
        assert!(!player.flying);
        assert!((player.feet.y - 1.42).abs() < 1e-6);
        player.advance(TICK * 5, idle, &WORLD);
        player.press_jump();
        player.advance(TICK, idle, &WORLD);
        assert!(player.flying);
        // Two distinct physical presses inside one tick switch flight off.
        player.press_jump();
        player.press_jump();
        player.advance(TICK, idle, &WORLD);
        assert!(!player.flying);

        let mut late = walking();
        late.press_jump();
        late.advance(TICK * 7, idle, &WORLD);
        late.press_jump();
        late.advance(TICK, idle, &WORLD);
        assert!(!late.flying);

        let mut held = walking();
        held.press_jump();
        for _ in 0..20 {
            held.advance(TICK, WalkInput { jump: true, ..idle }, &WORLD);
            assert!(!held.flying);
        }
    }

    #[test]
    fn flight_accelerates_hovers_descends_and_lands() {
        for (sprint, first_step) in [(false, 0.049), (true, 0.098)] {
            let mut player = WalkController::new([1.5, 8., 4.5], 0., 0.);
            player.press_jump();
            player.press_jump();
            let idle = WalkInput::default();
            player.advance(
                TICK,
                WalkInput {
                    forward: true,
                    sprint,
                    jump: true,
                    ..idle
                },
                &WORLD,
            );
            assert!(player.flying);
            assert!((player.feet.z - 4.5 - first_step).abs() < 1e-6);
            assert!((player.feet.y - 8.15).abs() < 1e-6);
            assert!((player.velocity.y - 0.09).abs() < 1e-6);
            for _ in 0..25 {
                player.advance(TICK, idle, &WORLD);
            }
            let hover = player.feet.y;
            player.advance(TICK, idle, &WORLD);
            assert_eq!(player.feet.y, hover);
            assert!((player.view().fov_multiplier - 1.1).abs() < 1e-6);
            let descend = WalkInput {
                crouch: true,
                ..idle
            };
            player.advance(TICK, descend, &WORLD);
            assert_eq!(player.pose, WalkPose::Standing);
            assert!((player.feet.y - hover + 0.15).abs() < 1e-6);
            for _ in 0..80 {
                player.advance(TICK, descend, &WORLD);
            }
            assert!(player.grounded && !player.flying);
            assert_eq!(player.pose, WalkPose::Crouching);
        }
    }

    #[test]
    fn sneaking_lowers_the_eye_and_holds_the_schematic_edge() {
        let mut player = walking();
        let sneak = WalkInput {
            forward: true,
            crouch: true,
            ..Default::default()
        };
        player.advance(TICK, sneak, &WORLD);
        assert!((player.feet.x - 1.5 - 0.0294).abs() < 1e-6);
        assert!((player.eye_height - 1.445).abs() < 1e-6);
        for _ in 0..350 {
            player.advance(TICK, sneak, &WORLD);
        }
        assert!(player.feet.x > 6.);
        assert!(player.grounded && (player.feet.y - 1.).abs() < 1e-6);
        assert!((player.view().eye_height - 1.27).abs() < 1e-6);
        let exit = WalkInput {
            crouch: false,
            ..sneak
        };
        for _ in 0..15 {
            player.advance(TICK, exit, &WORLD);
        }
        assert!(!player.grounded && player.feet.y < 0.);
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
        let crouched = camera.with_walk_view(WalkView {
            eye_height: 1.27,
            ..walker.view()
        });
        assert!(
            placed(&crouched)
                .player_eye()
                .distance(Vec3::new(5., 2.27, 3.))
                < 1e-6
        );
        assert_eq!(edit.camera_anchor(), feet);
        assert_eq!(edit.player_eye(), Vec3::new(27., 5.62, 16.));
    }
}
