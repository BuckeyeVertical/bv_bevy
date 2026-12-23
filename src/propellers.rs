//! Spins the drone's propellers while it is off the ground.
//!
//! The simulation state carries no motor speeds, so height decides whether the
//! motors run. A real propeller turns too fast to see: drawn blade by blade it
//! would flicker or appear to run backwards. As it speeds up, the blades fade
//! into a [`BlurDisc`], densest where a blade spends the most time.
//!
//! Propellers are the model's nodes named `Prop_*`, each with its origin at the
//! hub. A model without them is left alone.

use std::f32::consts::{PI, TAU};

use bevy::{
    asset::RenderAssetUsages, light::NotShadowCaster, mesh::Indices, prelude::*,
    render::render_resource::PrimitiveTopology,
};

use crate::sim::{SimEntity, SimUpdateSet, SmoothedPose, VEHICLE_ID};

const NODE_PREFIX: &str = "Prop_";
/// Landed, the vehicle reports a height of -0.013 m.
const AIRBORNE_HEIGHT_M: f32 = 0.05;
const FLIGHT_REV_PER_S: f32 = 50.0;
/// Time constants. Spinning up takes about a second from still to fully blurred.
const SPIN_UP_S: f32 = 3.0;
const SPIN_DOWN_S: f32 = 0.9;
/// Below this the propeller is stopped, rather than creeping forever.
const STOPPED_REV_PER_S: f32 = 0.05;
/// The blades fade into the blur disc between these speeds.
const BLUR_START_REV_PER_S: f32 = 4.0;
const BLUR_FULL_REV_PER_S: f32 = 14.0;
/// How fast the disc's smears turn: visibly moving, but too slow to flicker.
const SMEAR_REV_PER_S: f32 = 3.0;
/// Disc opacity between the blade smears and at the middle of one, relative to
/// the square root of the blade coverage. The coverage itself, blended in
/// linear light, is too faint to see; these are tuned by eye.
const SMEAR_MIN: f32 = 1.3;
const SMEAR_MAX: f32 = 3.5;
/// Higher makes the smears narrower.
const SMEAR_SHARPNESS: f32 = 4.0;
const MAX_OPACITY: f32 = 0.9;
/// Darkens the blade colour, so the blur also shows against dark ground.
const BLUR_TINT: f32 = 0.4;

const BLADES: f32 = 2.0;
const DISC_SEGMENTS: u32 = 96;
/// Blade width seen from above at each radius (m), measured from the model.
const BLADE_WIDTHS: [(f32, f32); 11] = [
    (0.0, 0.026),
    (0.02, 0.028),
    (0.05, 0.037),
    (0.07, 0.048),
    (0.09, 0.054),
    (0.13, 0.054),
    (0.17, 0.041),
    (0.21, 0.034),
    (0.25, 0.028),
    (0.275, 0.016),
    (0.282, 0.0),
];

pub struct PropellerPlugin;

impl Plugin for PropellerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (add_propellers, spin_propellers.after(SimUpdateSet::Smooth)));
    }
}

/// A propeller's blades. Positive `direction` is counterclockwise from above.
#[derive(Component)]
struct Blades {
    direction: f32,
    angle: f32,
}

/// The translucent disc a fast propeller looks like.
#[derive(Component)]
struct BlurDisc {
    direction: f32,
    angle: f32,
}

fn add_propellers(
    mut commands: Commands,
    added: Query<(Entity, &ChildOf, &MeshMaterial3d<StandardMaterial>), (Added<Mesh3d>, Without<BlurDisc>)>,
    nodes: Query<(&Name, &Transform)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (entity, parent, material) in &added {
        let Ok((name, hub)) = nodes.get(parent.parent()) else { continue };
        if !name.starts_with(NODE_PREFIX) {
            continue;
        }
        let direction = spin_direction(hub.translation);
        commands.entity(entity).insert(Blades { direction, angle: 0.0 });

        let mut blur = materials.get(&material.0).cloned().unwrap_or_default();
        blur.base_color.set_alpha(0.0);
        blur.alpha_mode = AlphaMode::Blend;
        blur.double_sided = true;
        blur.cull_mode = None;
        // Moving blades average out any highlight.
        blur.perceptual_roughness = 1.0;
        commands.spawn((
            ChildOf(parent.parent()),
            BlurDisc { direction, angle: 0.0 },
            Mesh3d(meshes.add(blur_disc_mesh())),
            MeshMaterial3d(materials.add(blur)),
            NotShadowCaster,
            Visibility::Hidden,
        ));
    }
}

#[allow(clippy::type_complexity)]
fn spin_propellers(
    time: Res<Time>,
    mut rev_per_s: Local<f32>,
    vehicles: Query<(&SimEntity, &SmoothedPose)>,
    mut blades: Query<
        (&mut Blades, &mut Transform, &mut Visibility, &MeshMaterial3d<StandardMaterial>),
        Without<BlurDisc>,
    >,
    mut discs: Query<
        (&mut BlurDisc, &mut Transform, &mut Visibility, &MeshMaterial3d<StandardMaterial>),
        Without<Blades>,
    >,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let airborne = vehicles
        .iter()
        .any(|(entity, pose)| entity.id() == VEHICLE_ID && pose.0.translation.y > AIRBORNE_HEIGHT_M);
    let dt = time.delta_secs();
    *rev_per_s = next_speed(*rev_per_s, airborne, dt);
    let blur = blur_amount(*rev_per_s);

    for (mut blades, mut transform, mut visibility, material) in &mut blades {
        blades.angle = (blades.angle + blades.direction * *rev_per_s * TAU * dt) % TAU;
        transform.rotation = Quat::from_rotation_y(blades.angle);
        visibility.set_if_neq(visible_if(blur < 1.0));
        // Opaque whenever fully visible, so stopped blades sort like the airframe.
        let mode = if blur > 0.0 { AlphaMode::Blend } else { AlphaMode::Opaque };
        fade(&mut materials, material, 1.0 - blur, mode);
    }
    for (mut disc, mut transform, mut visibility, material) in &mut discs {
        disc.angle = (disc.angle + disc.direction * SMEAR_REV_PER_S * TAU * dt) % TAU;
        transform.rotation = Quat::from_rotation_y(disc.angle);
        visibility.set_if_neq(visible_if(blur > 0.0));
        // Always blended: even at full strength the disc is mostly see-through.
        fade(&mut materials, material, blur, AlphaMode::Blend);
    }
}

/// PX4's x500 motors: front right and rear left turn counterclockwise, the
/// other two clockwise. The model faces -z with +x to its right.
fn spin_direction(hub: Vec3) -> f32 {
    if hub.x * hub.z < 0.0 { 1.0 } else { -1.0 }
}

fn next_speed(rev_per_s: f32, airborne: bool, dt: f32) -> f32 {
    let (target, time_constant) =
        if airborne { (FLIGHT_REV_PER_S, SPIN_UP_S) } else { (0.0, SPIN_DOWN_S) };
    let next = target + (rev_per_s - target) * (-dt / time_constant).exp();
    if !airborne && next < STOPPED_REV_PER_S { 0.0 } else { next }
}

/// 0 when only the blades show, 1 when only the disc does.
fn blur_amount(rev_per_s: f32) -> f32 {
    ((rev_per_s - BLUR_START_REV_PER_S) / (BLUR_FULL_REV_PER_S - BLUR_START_REV_PER_S)).clamp(0.0, 1.0)
}

fn visible_if(visible: bool) -> Visibility {
    if visible { Visibility::Inherited } else { Visibility::Hidden }
}

/// Set a material's opacity, touching it only when that changes.
fn fade(
    materials: &mut Assets<StandardMaterial>,
    material: &MeshMaterial3d<StandardMaterial>,
    alpha: f32,
    mode: AlphaMode,
) {
    if materials.get(&material.0).is_none_or(|current| current.base_color.alpha() == alpha) {
        return;
    }
    if let Some(mut current) = materials.get_mut(&material.0) {
        current.base_color.set_alpha(alpha);
        current.alpha_mode = mode;
    }
}

/// Fraction of a turn during which a blade covers a point at `radius`.
fn blade_coverage(radius: f32, width: f32) -> f32 {
    let circumference = 2.0 * PI * radius;
    if circumference <= BLADES * width { 1.0 } else { BLADES * width / circumference }
}

/// Disc opacity at `angle`, with one soft smear per blade.
fn blur_opacity(coverage: f32, angle: f32) -> f32 {
    let along_blade = 0.5 + 0.5 * (BLADES * angle).cos();
    let smear = SMEAR_MIN + (SMEAR_MAX - SMEAR_MIN) * along_blade.powf(SMEAR_SHARPNESS);
    (coverage.sqrt() * smear).min(MAX_OPACITY)
}

/// A flat disc with the blur in its vertex colours.
fn blur_disc_mesh() -> Mesh {
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    for (radius, width) in BLADE_WIDTHS {
        let coverage = blade_coverage(radius, width);
        for segment in 0..=DISC_SEGMENTS {
            let angle = TAU * segment as f32 / DISC_SEGMENTS as f32;
            positions.push([radius * angle.cos(), 0.0, radius * angle.sin()]);
            colors.push([BLUR_TINT, BLUR_TINT, BLUR_TINT, blur_opacity(coverage, angle)]);
        }
    }

    let stride = DISC_SEGMENTS + 1;
    let mut indices = Vec::new();
    for ring in 0..BLADE_WIDTHS.len() as u32 - 1 {
        for segment in 0..DISC_SEGMENTS {
            let inner = ring * stride + segment;
            let outer = inner + stride;
            indices.extend([inner, inner + 1, outer, inner + 1, outer + 1, outer]);
        }
    }

    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mut speed: f32, airborne: bool, seconds: f32) -> f32 {
        for _ in 0..(seconds * 60.0) as u32 {
            speed = next_speed(speed, airborne, 1.0 / 60.0);
        }
        speed
    }

    #[test]
    fn propellers_blur_in_flight_and_stop_after_landing() {
        assert_eq!(run(0.0, false, 5.0), 0.0);
        let flying = run(0.0, true, 5.0);
        assert_eq!(blur_amount(flying), 1.0);
        assert_eq!(run(flying, false, 10.0), 0.0);
        assert_eq!(blur_amount(0.0), 0.0);
    }

    #[test]
    fn takeoff_spin_up_is_visible_but_short() {
        assert_eq!(blur_amount(run(0.0, true, 0.2)), 0.0);
        let halfway = blur_amount(run(0.0, true, 0.6));
        assert!((0.2..0.8).contains(&halfway), "{halfway}");
        assert_eq!(blur_amount(run(0.0, true, 1.1)), 1.0);
    }

    #[test]
    fn blur_disc_stays_see_through_at_full_speed() {
        let mut materials = Assets::<StandardMaterial>::default();
        let disc = MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::BLACK.with_alpha(0.0),
            alpha_mode: AlphaMode::Blend,
            ..default()
        }));
        fade(&mut materials, &disc, 1.0, AlphaMode::Blend);
        let material = materials.get(&disc.0).unwrap();
        assert_eq!(material.base_color.alpha(), 1.0);
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
    }

    #[test]
    fn neighbouring_propellers_turn_opposite_ways() {
        let front_right = spin_direction(Vec3::new(0.3, 0.0, -0.3));
        assert_eq!(front_right, 1.0);
        assert_eq!(spin_direction(Vec3::new(-0.3, 0.0, 0.3)), front_right);
        assert_eq!(spin_direction(Vec3::new(-0.3, 0.0, -0.3)), -front_right);
        assert_eq!(spin_direction(Vec3::new(0.3, 0.0, 0.3)), -front_right);
    }

    #[test]
    fn blur_is_solid_at_the_hub_and_clear_at_the_tip() {
        let alphas: Vec<f32> =
            BLADE_WIDTHS.iter().map(|&(radius, width)| blade_coverage(radius, width)).collect();
        assert_eq!(alphas[0], 1.0);
        assert_eq!(alphas[alphas.len() - 1], 0.0);
        assert!(alphas.windows(2).all(|pair| pair[1] <= pair[0]), "{alphas:?}");
    }
}
