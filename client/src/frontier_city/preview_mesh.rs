//! Small studio views of retail exterior meshes for the paged building browser.
//! The archive reader, vertex projection and depth buffer stay on the worker.
use poc_client::snapshot::{
    disk::DiskVfs, native_world::occurrence_transform, resolver::Resolution, sha256,
};
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use std::sync::atomic::AtomicBool;
use swg_iff::formats::{
    mesh::{MeshAppearance, PrimitiveType},
    portal::PortalLayout,
};

const W: usize = 192;
const H: usize = 108;

// The file is generated in memory from the player's mounted retail archive.
pub(super) struct Portrait(Vec<[u8; 4]>);
impl Portrait {
    pub(super) fn image(&self) -> Image {
        let mut pixels = Vec::with_capacity(W * H * 4);
        for &[count, r, g, b] in &self.0 {
            for _ in 0..count {
                pixels.extend_from_slice(&[r, g, b, 255]);
            }
        }
        Image::new(
            Extent3d {
                width: W as u32,
                height: H as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        )
    }
}
struct Surface {
    pixels: Vec<[u8; 4]>,
    channel: usize,
}
type Materials = std::collections::HashMap<Vec<u8>, Option<std::sync::Arc<Surface>>>;
fn material(reader: &mut Resolution<'_>, mesh: &[u8], shader: &[u8]) -> Result<Surface, String> {
    use swg_iff::formats::shader::{AssetReference, ShaderTemplate};
    // A portrait needs only the source colour binding. Reading an effect's
    // vertex/pixel programs for every turn adds work unrelated to this image.
    let shader_bytes = reader.read(shader)?;
    let binding=match ShaderTemplate::parse(&shader_bytes).map_err(|e|e.to_string())? {
        ShaderTemplate::Static(s)=>s.textures.iter().find(|t|t.tag.0==*b"MAIN"&&!t.stored_placeholder)
            .and_then(|t|t.file_name.clone()).map(|p|{
                let masked=!s.alpha_reference_values.is_empty() || matches!(&s.effect,AssetReference::Name(e) if String::from_utf8_lossy(e).contains("alpha"));
                (p,s.texture_coordinate_sets.iter().find(|c|c.tag.0==*b"MAIN").map_or(0,|c|usize::from(c.value)),masked)
            }),
        _=>None,
    };
    let (tex, channel, masked) = match binding {
        Some(binding) => binding,
        None => {
            let mat = reader.skin_material(mesh, shader)?;
            (
                mat.main_texture,
                mat.native_shader
                    .texture_coordinate_sets
                    .iter()
                    .find(|c| c.tag.0 == *b"MAIN")
                    .map_or(0, |c| usize::from(c.value)),
                !mat.opaque_passes_only,
            )
        }
    };
    let bytes = reader.read(&tex)?;
    let image = poc_client::snapshot::native_skin_mesh::creator_pixels::decode(&bytes)?;
    let mut pixels = Vec::with_capacity(128 * 128);
    for y in 0..128 {
        for x in 0..128 {
            pixels.push(
                image
                    .sample((x as f32 + 0.5) / 128., (y as f32 + 0.5) / 128.)
                    .map(|v| (v * 255.) as u8),
            );
        }
    }
    if !masked {
        for p in &mut pixels {
            p[3] = 255;
        }
    }
    Ok(Surface { pixels, channel })
}
pub(super) struct Geometry(Vec<([(Vec3, Vec2); 3], Option<std::sync::Arc<Surface>>)>);
pub(super) type ModelCache = Option<(u64, Geometry)>;
pub(super) fn turned(
    vfs: &mut DiskVfs,
    template: &str,
    key: (u64, i32),
    cache: &mut ModelCache,
) -> Result<Image, String> {
    if cache.as_ref().is_none_or(|(id, _)| *id != key.0) {
        let path = appearance(vfs, template)?;
        *cache = Some((key.0, geometry(vfs, &path, &mut Materials::new())?));
    }
    portrait(&cache.as_ref().unwrap().1, key.1).map(|p| p.image())
}
pub(super) type Portraits = std::collections::HashMap<u64, std::sync::Arc<Portrait>>;
pub(super) fn prepare(
    vfs: &mut DiskVfs,
    names: &[String],
    atlas: &std::collections::BTreeMap<String, poc_client::snapshot::native_world::PreparedNativeWorld>,
) -> Portraits {
    let mut materials = Materials::new();
    let mut roots = std::collections::HashMap::new();
    let mut portraits = Portraits::new();
    let mut skipped = 0;
    for name in names {
        if atlas.contains_key(name) {
            continue;
        }
        let result = appearance(vfs, name).and_then(|path| {
            roots
                .entry(path.clone())
                .or_insert_with(|| {
                    geometry(vfs, &path, &mut materials)
                        .and_then(|g| portrait(&g, 0))
                        .map(std::sync::Arc::new)
                })
                .clone()
        });
        match result {
            Ok(portrait) => {
                portraits.insert(super::catalog::template_id(name), portrait);
            }
            Err(error) => {
                skipped += 1;
                eprintln!("FRONTIER_LIBRARY_NO_EXTERIOR {name} {error}");
            }
        }
    }
    let bytes = roots
        .values()
        .filter_map(|v| v.as_ref().ok())
        .map(|p| p.0.len() * 4)
        .sum::<usize>();
    println!(
        "FRONTIER_LIBRARY_PREVIEWS portraits={} skipped={skipped} packed_bytes={bytes}",
        portraits.len()
    );
    portraits
}
fn appearance(vfs: &mut DiskVfs, template: &str) -> Result<Vec<u8>, String> {
    let cancel = AtomicBool::new(false);
    let mut reader = Resolution::new_native(vfs, &cancel, sha256);
    let template = template.as_bytes();
    match reader.portal_layout_filename(template) {
        Ok(path) => {
            let bytes = reader.read(&path)?;
            Ok(PortalLayout::parse(&bytes)
                .map_err(|e| e.to_string())?
                .cells
                .first()
                .ok_or("Portal has no exterior cell")?
                .appearance_name
                .to_vec())
        }
        Err(_) => reader.appearance_filename(template),
    }
}
fn geometry(
    vfs: &mut DiskVfs,
    appearance: &[u8],
    materials: &mut Materials,
) -> Result<Geometry, String> {
    let cancel = AtomicBool::new(false);
    let mut reader = Resolution::new_native(vfs, &cancel, sha256);
    let parts = reader.mesh_parts(appearance, -1)?;
    let mut triangles = Vec::new();
    for part in parts {
        let bytes = reader.read(&part.mesh)?;
        let mesh = MeshAppearance::parse(&bytes).map_err(|e| e.to_string())?;
        let transform = occurrence_transform(part.transform)?;
        for group in mesh.primitives.shader_groups {
            let texture = match group.shader {
                swg_iff::formats::mesh::ShaderSource::Name(shader) => materials
                    .entry(shader.to_vec())
                    .or_insert_with(|| match material(&mut reader, &part.mesh, shader) {
                        Ok(surface) => Some(std::sync::Arc::new(surface)),
                        Err(e) => {
                            eprintln!(
                                "FRONTIER_PREVIEW_MATERIAL {} {e}",
                                String::from_utf8_lossy(shader)
                            );
                            None
                        }
                    })
                    .clone(),
                _ => None,
            };
            for primitive in group.primitives {
                let mut positions = Vec::with_capacity(primitive.vertices.vertices.len());
                for vertex in primitive.vertices.vertices {
                    let [x, y, z] = vertex.position.ok_or("Missing stock vertex position")?;
                    let p = transform.transform_point(Vec3::new(-x, y, z));
                    if !p.is_finite() {
                        return Err("Invalid stock vertex".into());
                    }
                    let uv = vertex
                        .texture_coordinates
                        .get(texture.as_ref().map_or(0, |t| t.channel))
                        .map(|c| c.as_slice())
                        .unwrap_or(&[]);
                    positions.push((
                        p,
                        Vec2::new(
                            uv.first().copied().unwrap_or(0.),
                            uv.get(1).copied().unwrap_or(0.),
                        ),
                    ));
                }
                let indices = primitive.indices.as_ref();
                let count = indices.map_or(positions.len(), |i| i.len());
                let index = |i| -> Option<(Vec3, Vec2)> {
                    let j = match indices {
                        Some(buffer) => usize::try_from(buffer.get(i)?).ok()?,
                        None => i,
                    };
                    positions.get(j).copied()
                };
                use PrimitiveType::*;
                let step = match primitive.primitive_type {
                    IndexedTriangleList | TriangleList => 3,
                    IndexedTriangleFan | TriangleFan | IndexedTriangleStrip | TriangleStrip => 1,
                    _ => continue,
                };
                for n in (0..count.saturating_sub(2)).step_by(step) {
                    let first =
                        if matches!(primitive.primitive_type, IndexedTriangleFan | TriangleFan) {
                            0
                        } else {
                            n
                        };
                    let tri = [index(first), index(n + 1), index(n + 2)]
                        .map(|v| v.ok_or("Invalid stock triangle"));
                    let [a, b, c] = tri;
                    let tri = [a?, b?, c?];
                    if triangles.len() >= 500_000 {
                        return Err("Preview triangle budget exceeded".into());
                    }
                    triangles.push((tri, texture.clone()));
                }
            }
        }
    }
    if triangles.is_empty() {
        return Err("No visible stock triangles".into());
    }
    Ok(Geometry(triangles))
}
fn portrait(geometry: &Geometry, heading: i32) -> Result<Portrait, String> {
    let view = Transform::from_xyz(26., 24., 42.)
        .looking_at(Vec3::ZERO, Vec3::Y)
        .rotation
        .inverse()
        * Quat::from_rotation_y(-(heading as f32).to_radians());
    let mut low = Vec2::splat(f32::INFINITY);
    let mut high = Vec2::splat(f32::NEG_INFINITY);
    for (tri, _) in &geometry.0 {
        for &(p, _) in tri {
            let v = (view * p).truncate();
            low = low.min(v);
            high = high.max(v);
        }
    }
    let scale = ((W as f32 - 12.) / (high.x - low.x).max(0.001))
        .min((H as f32 - 10.) / (high.y - low.y).max(0.001));
    let center = (high + low) * 0.5;
    let mut depth = vec![f32::NEG_INFINITY; W * H];
    let mut pixels = [17u8, 22, 26].repeat(W * H);
    let light = Vec3::new(-0.45, 0.75, 0.5).normalize();
    for (tri, texture) in &geometry.0 {
        let [(a, ua), (b, ub), (c, uc)] = tri.map(|(p, uv)| (view * p, uv));
        let mut normal = (b - a).cross(c - a).normalize_or_zero();
        if normal.z < 0. {
            normal = -normal;
        }
        let shade = 0.53 + 0.46 * normal.dot(light).max(0.);

        let [a, b, c] = [a, b, c].map(|p| {
            Vec3::new(
                (p.x - center.x) * scale + W as f32 * 0.5,
                (center.y - p.y) * scale + H as f32 * 0.5,
                p.z,
            )
        });
        let edge = |a: Vec3, b: Vec3, p: Vec2| (b - a).truncate().perp_dot(p - a.truncate());
        let area = edge(a, b, c.truncate());
        if area.abs() < 0.00001 {
            continue;
        }
        let min = a.min(b).min(c);
        let max = a.max(b).max(c);
        for y in min.y.floor() as usize..(max.y.ceil() as usize).min(H) {
            for x in min.x.floor() as usize..(max.x.ceil() as usize).min(W) {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let u = edge(b, c, p) / area;
                let v = edge(c, a, p) / area;
                let w = 1. - u - v;
                let z = u * a.z + v * b.z + w * c.z;
                let i = y * W + x;
                if u >= 0. && v >= 0. && w >= 0. && z > depth[i] {
                    let color = texture.as_ref().map_or([212, 210, 200, 255], |tex| {
                        let uv = ua * u + ub * v + uc * w;
                        let index = |f: f32| (f.rem_euclid(1.) * 128.) as usize % 128;
                        tex.pixels[index(uv.y) * 128 + index(uv.x)]
                    });
                    if color[3] < 64 {
                        continue;
                    }
                    depth[i] = z;
                    for k in 0..3 {
                        pixels[i * 3 + k] = (color[k] as f32 * shade) as u8;
                    }
                }
            }
        }
    }
    if !depth.iter().any(|v| v.is_finite()) {
        return Err("Stock mesh has no visible surface".into());
    }
    let mut runs = Vec::<[u8; 4]>::new();
    for pixel in pixels.chunks_exact(3) {
        if let Some(run) = runs.last_mut()
            && run[1..] == *pixel
            && run[0] < 255
        {
            run[0] += 1;
        } else {
            runs.push([1, pixel[0], pixel[1], pixel[2]]);
        }
    }
    Ok(Portrait(runs))
}
