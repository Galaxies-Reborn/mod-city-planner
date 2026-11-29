//! Shared poses sampled from the retail seated and walking animations.
use poc_client::snapshot::{
    native_clip::channels::Channels, native_rig::NativeRig, native_surface::NativeSurfaceMaterial,
};
use bevy::{
    mesh::{VertexAttributeValues, skinning::SkinnedMesh},
    prelude::*,
};
use std::sync::atomic::AtomicBool;
use swg_iff::formats::skeletal::AnimationTemplate;

pub(super) fn palette(
    bytes: &[u8],
    rig: &NativeRig,
    cancel: &AtomicBool,
) -> Result<Vec<Mat4>, String> {
    let clip = AnimationTemplate::parse(bytes).map_err(|error| error.to_string())?;
    pose_palette(&Channels::new(clip)?, rig, 0., cancel)
}

fn pose_palette(
    clip: &Channels,
    rig: &NativeRig,
    frame: f32,
    cancel: &AtomicBool,
) -> Result<Vec<Mat4>, String> {
    let locals = clip.pose(rig, frame, cancel)?;
    let mut globals = Vec::with_capacity(locals.len());
    for (local, joint) in locals.iter().zip(&rig.joints) {
        let parent = joint.parent.map_or(Mat4::IDENTITY, |i| globals[i]);
        globals.push(parent * local.to_matrix());
    }
    Ok(globals
        .into_iter()
        .zip(&rig.inverse_bindposes)
        .map(|(pose, inverse)| pose * *inverse)
        .collect())
}

fn rigid(mut mesh: Mesh, palette: &[Mat4]) -> Result<Mesh, String> {
    let Some(VertexAttributeValues::Uint16x4(joints)) =
        mesh.remove_attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
    else {
        return Err("driver joint indices".into());
    };
    let Some(VertexAttributeValues::Float32x4(weights)) =
        mesh.remove_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
    else {
        return Err("driver skin weights".into());
    };
    let transforms = joints
        .iter()
        .zip(weights)
        .map(|(joints, weights)| {
            let mut matrix = Mat4::ZERO;
            for (&index, weight) in joints.iter().zip(weights) {
                if weight > 0. {
                    matrix += *palette
                        .get(usize::from(index))
                        .ok_or("driver joint outside seated palette")?
                        * weight;
                }
            }
            Ok::<_, String>(matrix)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let Some(VertexAttributeValues::Float32x3(points)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    else {
        return Err("driver positions".into());
    };
    if points.len() != transforms.len() {
        return Err("driver vertex count mismatch".into());
    }
    for (point, transform) in points.iter_mut().zip(&transforms) {
        *point = transform
            .transform_point3(Vec3::from_array(*point))
            .to_array();
    }
    if let Some(VertexAttributeValues::Float32x3(normals)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
    {
        for (normal, transform) in normals.iter_mut().zip(&transforms) {
            *normal = transform
                .transform_vector3(Vec3::from_array(*normal))
                .normalize_or_zero()
                .to_array();
        }
    }
    if let Some(VertexAttributeValues::Float32x4(tangents)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_TANGENT)
    {
        for (tangent, transform) in tangents.iter_mut().zip(&transforms) {
            let t = Vec4::from_array(*tangent);
            *tangent = transform
                .transform_vector3(t.truncate())
                .normalize_or_zero()
                .extend(t.w)
                .to_array();
        }
    }
    Ok(mesh)
}

pub(super) fn bake(
    world: &mut World,
    rig: &mut World,
    palette: &[Mat4],
) -> Result<Handle<WorldAsset>, String> {
    let mut seated = World::new();
    let mut meshes = world.resource_mut::<Assets<Mesh>>();
    for (handle, material, visibility) in rig.query_filtered::<(&Mesh3d, &MeshMaterial3d<NativeSurfaceMaterial>, &Visibility), With<SkinnedMesh>>().iter(rig) {
        if *visibility == Visibility::Hidden { continue; }
        let mesh = meshes.get(handle).ok_or("driver skin mesh missing")?.clone();
        seated.spawn((Mesh3d(meshes.add(rigid(mesh, palette)?)), material.clone()));
    }
    if seated.entities().len() == 0 {
        return Err("empty seated model".into());
    }
    Ok(world
        .resource_mut::<Assets<WorldAsset>>()
        .add(WorldAsset::new(seated)))
}

pub(super) struct WalkSamples {
    poses: Vec<Vec<Mat4>>,
    duration: f32,
}
pub(super) fn walk_samples(
    bytes: &[u8],
    rig: &NativeRig,
    cancel: &AtomicBool,
) -> Result<WalkSamples, String> {
    let clip = Channels::new(AnimationTemplate::parse(bytes).map_err(|e| e.to_string())?)?;
    let frames = clip.frames as f32;
    let poses = (0..8)
        .map(|i| pose_palette(&clip, rig, frames * i as f32 / 8., cancel))
        .collect::<Result<_, _>>()?;
    Ok(WalkSamples {
        poses,
        duration: frames / clip.fps,
    })
}

pub(super) struct WalkCycle {
    parts: Vec<(
        MeshMaterial3d<NativeSurfaceMaterial>,
        std::sync::Arc<[Handle<Mesh>]>,
    )>,
    duration: f32,
}
#[derive(Component)]
pub(super) struct WalkingPart {
    frames: std::sync::Arc<[Handle<Mesh>]>,
    duration: f32,
    phase: f32,
}
impl WalkCycle {
    pub(super) fn spawn(&self, commands: &mut Commands, root: Entity, phase: f32) {
        for (material, frames) in &self.parts {
            commands.spawn((
                ChildOf(root),
                Mesh3d(frames[0].clone()),
                material.clone(),
                WalkingPart {
                    frames: frames.clone(),
                    duration: self.duration,
                    phase,
                },
            ));
        }
    }
}
pub(super) fn animate(
    time: Res<Time>,
    mut parts: Query<(&WalkingPart, &ChildOf, &mut Mesh3d)>,
    travel: Query<&super::streets::Traveller>,
) {
    for (part, parent, mut mesh) in &mut parts {
        let Ok(walker) = travel.get(parent.parent()) else {
            continue;
        };
        let frame = if walker.walking {
            (((time.elapsed_secs() / part.duration + part.phase).fract() * part.frames.len() as f32)
                as usize)
                .min(part.frames.len() - 1)
        } else {
            0
        };
        if mesh.0 != part.frames[frame] {
            mesh.0 = part.frames[frame].clone();
        }
    }
}
pub(super) fn walk_cycle(
    world: &mut World,
    rig: &mut World,
    samples: WalkSamples,
) -> Result<WalkCycle, String> {
    let mut parts = Vec::new();
    let mut meshes = world.resource_mut::<Assets<Mesh>>();
    for (handle,material,visibility) in rig.query_filtered::<(&Mesh3d,&MeshMaterial3d<NativeSurfaceMaterial>,&Visibility),With<SkinnedMesh>>().iter(rig){
        if *visibility==Visibility::Hidden {continue;}
        let source=meshes.get(handle).ok_or("walking mesh missing")?.clone();
        let frames=samples.poses.iter().map(|pose|Ok(meshes.add(rigid(source.clone(),pose)?))).collect::<Result<Vec<_>,String>>()?;
        parts.push((material.clone(),frames.into()));
    }
    if parts.is_empty() {
        return Err("empty walking model".into());
    }
    Ok(WalkCycle {
        parts,
        duration: samples.duration,
    })
}
