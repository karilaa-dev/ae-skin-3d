//! Minecraft 26.3's empty-handed HumanoidModel pose for detached walk cameras.
//! Angles are radians in model coordinates, with joints measured in skin pixels.
use crate::{Hand, Part, WalkView, walk::wrap_angle};
use glam::{EulerRot, Mat4, Vec3};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Default)]
struct Joint {
    offset: Vec3,
    rotation: Vec3,
}

impl Joint {
    fn transform(self, rest: Mat4) -> Mat4 {
        let Vec3 { x, y, z } = self.rotation;
        Mat4::from_translation(self.offset) * rest * Mat4::from_euler(EulerRot::ZYX, z, y, x)
    }
}

pub(crate) struct AvatarPose {
    head: Joint,
    body: Joint,
    arms: [Joint; 2],
    legs: [Joint; 2],
}

impl AvatarPose {
    pub fn new(view: WalkView, hand: Hand, swing: f32) -> Self {
        let swing = swing.clamp(0., 1.);
        let twist = (swing.sqrt() * TAU).sin() * 0.2 * if hand == Hand::Right { 1. } else { -1. };
        let stride = (view.gait_position * 0.6662).cos() * view.gait_speed;
        let mut pose = Self {
            head: Joint {
                rotation: Vec3::new(view.pitch, wrap_angle(view.yaw - view.body_yaw), 0.),
                ..Default::default()
            },
            body: Joint {
                rotation: Vec3::Y * twist,
                ..Default::default()
            },
            arms: [Joint::default(); 2],
            legs: [Joint::default(); 2],
        };
        let (sin_twist, cos_twist) = twist.sin_cos();
        for (i, side) in [1., -1.].into_iter().enumerate() {
            // Minecraft's right arm is on the model's negative X side.
            pose.arms[i].offset = Vec3::new(-5. * cos_twist * side, 2., 5. * sin_twist * side);
            pose.legs[i].offset = Vec3::new(-1.9 * side, 12., 0.);
            pose.arms[i].rotation = Vec3::new(-stride * side, twist, 0.);
            pose.legs[i].rotation = Vec3::new(1.4 * stride * side, 0.005 * side, 0.005 * side);
        }
        // HumanoidModel.setupAttackAnimation also moves the left shoulder
        // forward slightly when the torso turns, regardless of the attack hand.
        pose.arms[1].rotation.x += twist;
        let attack = &mut pose.arms[usize::from(hand == Hand::Left)].rotation;
        let downstroke = ((1. - (1. - swing).powi(4)) * PI).sin();
        let follow_through = (swing * PI).sin();
        attack.x -= downstroke * 1.2 + follow_through * (0.7 - view.pitch) * 0.75;
        attack.y += twist * 2.;
        attack.z -= follow_through * 0.4;

        if view.crouching {
            pose.head.offset.y += 4.2;
            pose.body.offset.y += 3.2;
            pose.body.rotation.x = 0.5;
        }
        for (i, side) in [1., -1.].into_iter().enumerate() {
            if view.crouching {
                pose.arms[i].offset.y += 3.2;
                pose.arms[i].rotation.x += 0.4;
                pose.legs[i].offset.z += 4.;
            }
            // AnimationUtils.bobModelPart is applied after attacks and crouching.
            pose.arms[i].rotation.z += side * ((view.age_in_ticks * 0.09).cos() * 0.05 + 0.05);
            pose.arms[i].rotation.x += side * (view.age_in_ticks * 0.067).sin() * 0.05;
        }
        pose
    }

    pub fn part(&self, part: &Part) -> Mat4 {
        let joint = match part.kind.as_str() {
            "Head" | "Helmet" => self.head,
            "Chest" | "ChestArmor" => self.body,
            "RightArm" | "RightArmArmor" => self.arms[0],
            "LeftArm" | "LeftArmArmor" => self.arms[1],
            "RightLeg" | "RightLegArmor" => self.legs[0],
            "LeftLeg" | "LeftLegArmor" => self.legs[1],
            _ => return part.pose,
        };
        // The Techne slim shoulders sit half a pixel lower, and the leg origins
        // have a small Z offset. Detached players use the Java model's joints.
        let mut basis = part.pose;
        basis.w_axis = glam::Vec4::W;
        joint.transform(basis)
    }

    pub fn accessory(&self, rest: Mat4) -> Mat4 {
        self.body.transform(Mat4::IDENTITY) * rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Model, Options, Scene, WalkController, WalkPerspective};

    #[test]
    fn empty_hand_attack_rotates_the_selected_arm_and_moves_both_shoulders() {
        let view = WalkController::new([0.; 3], 0., 0.).view();
        for (hand, side, index) in [(Hand::Right, 1., 0), (Hand::Left, -1., 1)] {
            let windup = AvatarPose::new(view, hand, 1. / 16.);
            assert!((windup.body.rotation.y - 0.2 * side).abs() < 1e-6);
            assert!((windup.arms[index].rotation.y - 0.6 * side).abs() < 1e-6);
            assert!((windup.arms[1 - index].rotation.y - 0.2 * side).abs() < 1e-6);
            assert_eq!(windup.arms[0].offset + windup.arms[1].offset, Vec3::Y * 4.);
            assert!((windup.arms[0].offset.z - 5. * (0.2_f32).sin() * side).abs() < 1e-6);

            let quarter = AvatarPose::new(view, hand, 0.25);
            // At one quarter the torso has untwisted while the arm is forward.
            let expected = -((1. - 0.75_f32.powi(4)) * PI).sin() * 1.2 - 0.525 * (PI / 4.).sin();
            assert!((quarter.arms[index].rotation.x - expected).abs() < 1e-6);
            assert!(quarter.arms[1 - index].rotation.x.abs() < 1e-6);
            let end = AvatarPose::new(view, hand, 1.);
            let rest = AvatarPose::new(view, hand, 0.);
            assert!((end.arms[index].rotation - rest.arms[index].rotation).length() < 1e-6);
        }
    }

    #[test]
    fn detached_skin_swings_around_its_joints_without_bouncing_the_root() {
        let model = Model::builtin("Players/Alex").unwrap();
        let texture = model.default_texture().unwrap();
        let options = Options {
            first_person: Some(Hand::Left),
            grass: false,
            hand_swing: 0.25,
            ..Default::default()
        };
        let mut view = WalkController::new([7., 4., 9.], 0., 0.).view();
        view.perspective = WalkPerspective::Behind;
        let head = model.parts.iter().position(|p| p.kind == "Head").unwrap();
        let left_wrist = |pose: &AvatarPose, kind: &str| {
            pose.part(model.parts.iter().find(|p| p.kind == kind).unwrap())
                .transform_point3(Vec3::Y * 10.)
        };
        let mut positions = Vec::new();
        for gait_speed in [0., 1.] {
            view.gait_speed = gait_speed;
            let pose = AvatarPose::new(view, Hand::Left, 0.25);
            assert_eq!(
                left_wrist(&pose, "LeftArm"),
                left_wrist(&pose, "LeftArmArmor")
            );
            let cam = Camera::default().with_walk_view(view);
            let scene = Scene::new(&model, &texture, &cam, &options);
            let face = scene
                .faces()
                .into_iter()
                .find(|face| face.part == head)
                .unwrap();
            positions.push(
                scene
                    .model_from_world()
                    .inverse()
                    .transform_point3(face.quad.p[0]),
            );
        }
        assert!(positions[0].distance(positions[1]) < 1e-5);
        let stand = AvatarPose::new(view, Hand::Left, 0.);
        assert!((stand.arms[0].rotation.x + 1.).abs() < 1e-6);
        assert!((stand.legs[0].rotation.x - 1.4).abs() < 1e-6);
        view.crouching = true;
        let crouch = AvatarPose::new(view, Hand::Left, 0.);
        assert_eq!(crouch.head.offset.y, 4.2);
        assert_eq!(crouch.legs[0].offset.z, 4.);
        assert_eq!(crouch.body.rotation.x, 0.5);
    }
}
