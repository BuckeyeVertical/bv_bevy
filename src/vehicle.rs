//! The drone model, drawn wherever the simulator says the vehicle is.

use bevy::{camera::visibility::RenderLayers, prelude::*};
use clap::ValueEnum;

use crate::camera::VEHICLE_RENDER_LAYER;
use crate::propellers::PropellerPlugin;
use crate::sim::{PoseHistory, SimEntity, SimUpdateSet, SmoothedPose, VEHICLE_ID};

/// Which drone to draw. Only the look changes, not the simulated vehicle.
#[derive(ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DroneModel {
    /// Coloured model with materials and spinning propellers.
    #[default]
    Presentable,
    /// Plain grey CAD model with landing gear.
    Cad,
}

/// A model file and where its origin is, in glTF units and axes (y up).
struct ModelSpec {
    path: &'static str,
    /// Metres per model unit.
    scale: f32,
    /// Midpoint between the motors (x, z), and the model's lowest point (y).
    base: Vec3,
}

impl DroneModel {
    fn spec(self) -> ModelSpec {
        match self {
            // Made with `tools/blender/drone_to_glb.py`.
            Self::Presentable => ModelSpec {
                path: "models/Drone_presentable.glb",
                scale: 1.0,
                base: Vec3::new(-0.016_05, -0.136_732, -0.007_575),
            },
            Self::Cad => ModelSpec {
                path: "models/Drone_optimized.glb",
                scale: 0.001,
                base: Vec3::new(626.729, 5.946, 626.644),
            },
        }
    }

    fn offset(self) -> Transform {
        let ModelSpec { scale, base, .. } = self.spec();
        Transform::from_translation(Vec3::Y * GAZEBO_FEET_ABOVE_ORIGIN - base * scale)
            .with_scale(Vec3::splat(scale))
    }
}

/// Gazebo's x500 origin sits at the bottom of its landing gear: landed on the
/// z = 0 ground plane it reports z = -0.013 m, so its feet are 1.3 cm above
/// the origin. Anchoring the model's lowest point there keeps it on the ground
/// (centring the model's bounding box instead buried its legs ~24 cm).
const GAZEBO_FEET_ABOVE_ORIGIN: f32 = 0.013;

pub struct VehiclePlugin(pub DroneModel);

impl Plugin for VehiclePlugin {
    fn build(&self, app: &mut App) {
        let model = self.0;
        let spawn = move |commands: Commands, assets: Res<AssetServer>| {
            spawn_vehicle(commands, assets, model);
        };
        app.add_plugins(PropellerPlugin)
            .add_systems(Startup, spawn)
            .add_systems(Update, apply_render_layer)
            .add_systems(Update, follow_smoothed_pose.after(SimUpdateSet::Smooth));
    }
}

/// Hidden until the simulator reports the vehicle.
fn spawn_vehicle(mut commands: Commands, asset_server: Res<AssetServer>, model: DroneModel) {
    commands
        .spawn((
            Name::new("Gazebo vehicle"),
            SimEntity::new(VEHICLE_ID),
            PoseHistory::default(),
            SmoothedPose::default(),
            Transform::default(),
            Visibility::Hidden,
        ))
        .with_children(|parent| spawn_visual(parent, &asset_server, model));
}

/// The drawn model, with its fixed offset from the vehicle's pose.
#[derive(Component)]
struct VehicleVisual {
    offset: Transform,
}

fn spawn_visual(parent: &mut ChildSpawnerCommands, asset_server: &AssetServer, model: DroneModel) {
    let scene = asset_server.load(GltfAssetLabel::Scene(0).from_asset(model.spec().path));
    let offset = model.offset();

    parent.spawn((
        Name::new("Buckeye Vertical drone visual"),
        VehicleVisual { offset },
        WorldAssetRoot(scene),
        offset,
    ));
}

/// Draw the drone model at the smoothed pose while its parent keeps the exact
/// simulator pose (see `sim::smoothing`): local = exact⁻¹ · smoothed · offset.
fn follow_smoothed_pose(
    vehicles: Query<(&Transform, &SmoothedPose, &Children), Without<VehicleVisual>>,
    mut visuals: Query<(&mut Transform, &VehicleVisual)>,
) {
    for (exact, smoothed, children) in &vehicles {
        let correction = Transform::from_matrix(exact.to_matrix().inverse()).mul_transform(smoothed.0);
        for child in children.iter() {
            if let Ok((mut transform, visual)) = visuals.get_mut(child) {
                *transform = correction.mul_transform(visual.offset);
            }
        }
    }
}

fn apply_render_layer(
    mut commands: Commands,
    added_meshes: Query<(Entity, &ChildOf), Added<Mesh3d>>,
    parents: Query<&ChildOf>,
    visual_roots: Query<(), With<VehicleVisual>>,
) {
    for (mesh, parent) in &added_meshes {
        let mut ancestor = parent.parent();

        loop {
            if visual_roots.contains(ancestor) {
                commands
                    .entity(mesh)
                    .insert(RenderLayers::layer(VEHICLE_RENDER_LAYER));
                break;
            }
            let Ok(parent) = parents.get(ancestor) else {
                break;
            };
            ancestor = parent.parent();
        }
    }
}
