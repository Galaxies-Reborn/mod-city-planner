//! Build city collections from the active retail archive's named regions and snapshot roots.
use super::catalog::template_id;
use poc_client::snapshot::disk::DiskVfs;
use std::collections::BTreeMap;
use swg_iff::formats::{
    datatable::{DataTable, Value},
    scene::WorldSnapshot,
};

pub(super) type Collections = BTreeMap<String, Vec<String>>;

fn read_scene(vfs: &mut DiskVfs, planet: &str, snapshot: &[u8]) -> Result<Collections, String> {
    let table_path = format!("datatables/clientregion/{planet}.iff");
    let table = DataTable::parse(&vfs.read(table_path.as_bytes(), 1024 * 1024)?.bytes)
        .map_err(|e| e.to_string())?;
    let col = |name: &[u8]| {
        table
            .column_index(name)
            .ok_or("Missing client-region column")
    };
    let (name, x, z, radius) = (col(b"Name")?, col(b"X")?, col(b"Z")?, col(b"Radius")?);
    #[derive(Default)]
    struct Region {
        circles: Vec<(f32, f32, f32)>,
        templates: BTreeMap<String, usize>,
    }
    let mut regions = BTreeMap::<String, Region>::new();
    for row in 0..table.row_count() {
        let Some(Value::String(name)) = table.cell(row, name) else {
            continue;
        };
        let Some((_, key)) = std::str::from_utf8(name)
            .ok()
            .and_then(|name| name.split_once(':'))
        else {
            continue;
        };
        let (Some(Value::Float(x)), Some(Value::Float(z)), Some(Value::Float(r))) = (
            table.cell(row, x),
            table.cell(row, z),
            table.cell(row, radius),
        ) else {
            continue;
        };
        if r.is_finite() && *r > 0. && x.is_finite() && z.is_finite() {
            let title = key
                .split('_')
                .map(super::catalog::title)
                .collect::<Vec<_>>()
                .join(" ");
            regions
                .entry(title)
                .or_default()
                .circles
                .push((*x, *z, r * r));
        }
    }
    if regions.is_empty() {
        return Ok(Collections::new());
    }
    let ws = WorldSnapshot::parse_bounded(&vfs.read(snapshot, 8 * 1024 * 1024)?.bytes)
        .map_err(|e| e.to_string())?;
    for node in &ws.roots {
        let Some(path) = ws
            .template_names
            .get(node.template_index as usize)
            .and_then(|n| std::str::from_utf8(n).ok())
        else {
            continue;
        };
        if !(path.starts_with("object/building/")
            || path.starts_with("object/static/structure/")
            || path.starts_with("object/installation/"))
        {
            continue;
        }
        for region in regions.values_mut() {
            if region.circles.iter().any(|&(x, z, r2)| {
                (node.position[0] - x).powi(2) + (node.position[2] - z).powi(2) <= r2
            }) {
                *region.templates.entry(path.to_owned()).or_default() += 1;
            }
        }
    }
    let mut result = Collections::new();
    for (name, region) in regions {
        let mut ranked: Vec<_> = region.templates.into_iter().collect();
        ranked.sort_by(|(a, n), (b, m)| {
            let rank = |s: &str| {
                (
                    !s.starts_with("object/building/"),
                    !["cantina", "capitol", "starport", "palace", "hotel", "bank"]
                        .iter()
                        .any(|word| s.contains(word)),
                )
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| m.cmp(n))
                .then_with(|| a.cmp(b))
        });
        let paths: Vec<_> = ranked.into_iter().map(|(p, _)| p).collect();
        if !paths.is_empty() {
            println!(
                "FRONTIER_SNAPSHOT_CITY planet={planet} city={name:?} designs={} first={}",
                paths.len(),
                paths[0]
            );
            result.insert(format!("{name} · {}", super::catalog::title(planet)), paths);
        }
    }
    Ok(result)
}

pub(super) fn load(vfs: &mut DiskVfs) -> Collections {
    let mut collections = Collections::new();
    for planet in [
        "corellia",
        "dantooine",
        "dathomir",
        "endor",
        "lok",
        "naboo",
        "rori",
        "talus",
        "tatooine",
        "yavin4",
    ] {
        match read_scene(vfs, planet, format!("snapshot/{planet}.ws").as_bytes()) {
            Ok(groups) => collections.extend(groups),
            Err(error) => eprintln!("FRONTIER_SNAPSHOT_CITY_UNAVAILABLE planet={planet} {error}"),
        }
    }
    collections
}

pub(super) fn ids(groups: &Collections) -> Vec<(String, Vec<u64>)> {
    groups
        .iter()
        .map(|(city, paths)| (city.clone(), paths.iter().map(|p| template_id(p)).collect()))
        .collect()
}
