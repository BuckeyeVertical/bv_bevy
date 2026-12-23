//! Boxes the world's targets in each camera frame, so missions can be tested without a real detector.

use bevy::{camera::primitives::Aabb, ecs::system::SystemParam, prelude::*};
use serde::Serialize;

use super::PinholeIntrinsics;

/// Something a mission looks for, named as a detector would name it. Goes on the root of its model.
#[derive(Component)]
pub struct Target(pub &'static str);

/// Where a target is in a frame, in pixels: left, top, right, bottom.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TargetBox {
    pub label: &'static str,
    #[serde(rename = "box")]
    pub edges: [f32; 4],
}

#[derive(SystemParam)]
pub struct Targets<'w, 's> {
    targets: Query<'w, 's, (Entity, &'static Target)>,
    children: Query<'w, 's, &'static Children>,
    meshes: Query<'w, 's, (&'static Aabb, &'static GlobalTransform)>,
}

impl Targets<'_, '_> {
    /// Boxes every target the camera can see. Nothing is hidden behind anything else.
    pub fn in_view(&self, camera: &GlobalTransform, intrinsics: &PinholeIntrinsics) -> Vec<TargetBox> {
        self.targets
            .iter()
            .filter_map(|(root, target)| {
                let corners = self
                    .children
                    .iter_descendants(root)
                    .filter_map(|part| self.meshes.get(part).ok())
                    .flat_map(|(bounds, transform)| corners(bounds).map(|c| transform.transform_point(c)));
                let edges = box_around(corners, camera, intrinsics)?;
                Some(TargetBox { label: target.0, edges })
            })
            .collect()
    }
}

fn corners(bounds: &Aabb) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        let side = |bit: usize| if i & bit == 0 { -1.0 } else { 1.0 };
        Vec3::from(bounds.center) + Vec3::from(bounds.half_extents) * Vec3::new(side(1), side(2), side(4))
    })
}

/// The box around world points, cut to the frame, or `None` if they are behind the camera or out of view.
fn box_around(
    points: impl Iterator<Item = Vec3>,
    camera: &GlobalTransform,
    intrinsics: &PinholeIntrinsics,
) -> Option<[f32; 4]> {
    let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
    for point in points {
        let pixel = intrinsics.project_world_point(camera, point)?;
        min = min.min(pixel);
        max = max.max(pixel);
    }
    let min = min.max(Vec2::ZERO);
    let max = max.min(Vec2::new(intrinsics.width as f32, intrinsics.height as f32));
    (max - min).cmpge(Vec2::ONE).all().then_some([min.x, min.y, max.x, max.y])
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    const INTRINSICS: PinholeIntrinsics =
        PinholeIntrinsics { width: 200, height: 100, fx: 100.0, fy: 100.0, cx: 100.0, cy: 50.0 };

    fn boxed(center: Vec3, camera: Transform) -> Option<[f32; 4]> {
        let bounds = Aabb { center: center.into(), half_extents: Vec3::new(1.0, 0.0, 2.0).into() };
        box_around(corners(&bounds).into_iter(), &GlobalTransform::from(camera), &INTRINSICS)
    }

    fn looking_down(height: f32) -> Transform {
        Transform::from_xyz(0.0, height, 0.0).with_rotation(Quat::from_rotation_x(-FRAC_PI_2))
    }

    #[track_caller]
    fn assert_box(found: Option<[f32; 4]>, expected: [f32; 4]) {
        let found = found.expect("target should be in view");
        assert!(found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-3), "{found:?}");
    }

    #[test]
    fn boxes_a_target_from_above() {
        assert_box(boxed(Vec3::ZERO, looking_down(10.0)), [90.0, 30.0, 110.0, 70.0]);
        assert_box(boxed(Vec3::new(5.0, 0.0, 0.0), looking_down(10.0)), [140.0, 30.0, 160.0, 70.0]);
    }

    #[test]
    fn a_tilted_camera_moves_the_box() {
        let mut camera = looking_down(10.0);
        camera.rotate_x(0.1);
        let [_, top, _, bottom] = boxed(Vec3::ZERO, camera).unwrap();

        assert!((top + bottom) / 2.0 > 55.0, "{top} {bottom}");
    }

    #[test]
    fn cuts_the_box_to_the_frame_and_drops_targets_out_of_view() {
        assert_box(boxed(Vec3::new(10.0, 0.0, 0.0), looking_down(10.0)), [190.0, 30.0, 200.0, 70.0]);
        assert_eq!(boxed(Vec3::new(20.0, 0.0, 0.0), looking_down(10.0)), None);
        assert_eq!(boxed(Vec3::new(0.0, 20.0, 0.0), looking_down(10.0)), None);
        assert_eq!(box_around(std::iter::empty(), &GlobalTransform::IDENTITY, &INTRINSICS), None);
    }
}
