//! Browse archive metadata, resolving only exteriors in use by the city or placement cursor.
use super::{Session, Survey, art};
use poc_client::snapshot::{
    disk::DiskVfs,
    native_world::{PreparedNativeWorld, install_prepared_catalog},
};
use bevy::{prelude::*, render::renderer::RenderDevice};
use city_planner_rules::frontier_city::{Tool, Zone, plan::BuildingKind};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    thread::JoinHandle,
};

pub const PAGE: usize = 6;
#[derive(Clone, Copy)]
pub enum Control {
    Toggle,
    Close,
    ClearSearch,
    Group(i8),
    Collection(&'static str),
    Page(i8),
    Select(usize),
    Automatic,
    Turn(i32),
    Place,
}
#[derive(Default)]
pub struct Picker {
    pub open: bool,
    pub query: String,
    matches: Vec<u64>,
    allowed: Option<Vec<u64>>,
    group: Option<usize>,
    page: usize,
    pub inspect: Option<(u64, i32)>,
    pub selected: Option<u64>,
}

type Key = (u64, BuildingKind);
type Prepared = Result<(PreparedNativeWorld, art::ModelFit), String>;
#[derive(Resource)]
pub struct Library {
    groups: Vec<(String, Vec<u64>)>,
    paths: HashMap<u64, String>,
    duplicate_names: HashSet<String>,
    search_index: Vec<(u64, String)>,
    failed: HashSet<Key>,
    worker: Option<(Key, JoinHandle<(DiskVfs, Prepared)>)>,
    archive: Option<DiskVfs>,
    inspector_model: super::preview_mesh::ModelCache,
    inspection: Option<(
        (u64, i32),
        JoinHandle<(
            DiskVfs,
            super::preview_mesh::ModelCache,
            Result<Image, String>,
        )>,
    )>,
    pub(super) detail: Option<((u64, i32), Option<Handle<Image>>)>,
    packed: super::preview_mesh::Portraits,
    pub(super) portraits: HashMap<u64, Handle<Image>>,
    portrait_order: std::collections::VecDeque<u64>,
    last: Option<(Option<(u32, u32)>, Option<Key>)>,
    wanted: Vec<Key>,
}

pub fn template_id(path: &str) -> u64 {
    path.bytes().fold(0xcbf29ce484222325u64, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

impl Library {
    pub fn new(
        names: Vec<String>,
        archive: DiskVfs,
        featured: Vec<u64>,
        mut cities: Vec<(String, Vec<u64>)>,
        packed: super::preview_mesh::Portraits,
        city_atlas: impl Iterator<Item = u64>,
    ) -> Self {
        let mut groups: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        let mut paths = HashMap::new();
        let mut unique_names = HashSet::new();
        let mut duplicate_names = HashSet::new();
        let atlas: HashSet<_> = featured.iter().copied().chain(city_atlas).collect();
        let available = |id: &u64| atlas.contains(id) || packed.contains_key(id);
        for (_, items) in &mut cities {
            items.retain(&available);
        }
        cities.retain(|(_, items)| !items.is_empty());
        for path in names {
            let id = template_id(&path);
            if !available(&id) {
                paths.insert(id, path);
                continue;
            }
            if let Some((_, name)) = path.rsplit_once('/')
                && !unique_names.insert(name.to_owned())
            {
                duplicate_names.insert(name.to_owned());
            }
            let group = path
                .split('/')
                .nth(2)
                .unwrap_or("general")
                .replace('_', " ");
            groups.entry(group).or_default().push(id);
            paths.insert(id, path);
        }
        println!(
            "FRONTIER_PLANET_BUILDINGS groups={} templates={}",
            groups.len(),
            paths.len()
        );
        let mut search_text: HashMap<u64, String> = paths
            .iter()
            .filter(|(id, _)| available(id))
            .map(|(&id, path)| (id, path.clone()))
            .collect();
        for (city, ids) in &cities {
            for id in ids {
                if let Some(entry) = search_text.get_mut(id) {
                    entry.push(' ');
                    entry.push_str(&city.to_lowercase());
                }
            }
        }
        let mut search_index: Vec<_> = search_text.into_iter().collect();
        search_index.sort_by(|a, b| paths[&a.0].cmp(&paths[&b.0]));
        let mut groups: Vec<_> = cities.into_iter().chain(groups).collect();
        if !featured.is_empty() {
            groups.insert(0, ("Featured buildings".into(), featured));
        }
        Self {
            groups,
            paths,
            duplicate_names,
            search_index,
            failed: Default::default(),
            worker: None,
            archive: Some(archive),
            inspector_model: None,
            inspection: None,
            detail: None,
            packed,
            portraits: Default::default(),
            portrait_order: Default::default(),
            last: None,
            wanted: vec![],
        }
    }
    fn group(&self, p: &Picker) -> usize {
        p.group.unwrap_or(0)
    }
    fn visible<'a>(&'a self, p: &'a Picker) -> &'a [u64] {
        if !p.query.is_empty() {
            return &p.matches;
        }
        if let Some(ids) = &p.allowed { return ids; }
        self.groups
            .get(self.group(p))
            .map_or(&[], |g| g.1.as_slice())
    }
    pub fn collection(&self, name: &str) -> Option<usize> {
        self.groups.iter().position(|(n, _)| n == name)
    }
    pub fn selected_collection(&self, p: &Picker, name: &str) -> bool {
        p.query.is_empty() && self.collection(name) == Some(self.group(p))
    }
    pub fn has_pages(&self, p: &Picker) -> bool {
        self.visible(p).len() > PAGE
    }
    pub fn entry(&self, p: &Picker, slot: usize) -> Option<u64> {
        self.visible(p).get(p.page * PAGE + slot).copied()
    }
    pub fn name(&self, id: u64) -> String {
        let Some((folder, file)) = self.paths.get(&id).and_then(|path| path.rsplit_once('/'))
        else {
            return String::new();
        };
        let label = file
            .trim_start_matches("shared_")
            .trim_end_matches(".iff")
            .replace('_', " ");
        if self.duplicate_names.contains(file) {
            let parent = folder
                .strip_prefix("object/building/")
                .or_else(|| folder.strip_prefix("object/installation/"))
                .unwrap_or(folder);
            format!("{label} · {}", title(&parent.replace('/', " / ")))
        } else {
            label
        }
    }
    pub fn heading(&self, p: &Picker) -> String {
        let count = self.visible(p).len();
        if count == 0 {
            return "No matching buildings".into();
        }
        let label = if p.allowed.is_some() && p.query.is_empty() { "Player structures" } else if p.query.is_empty() {
            self.groups[self.group(p)].0.as_str()
        } else {
            "Search results"
        };
        format!(
            "{}   ·   {} designs   ·   {}/{}",
            title(label),
            count,
            p.page + 1,
            count.div_ceil(PAGE)
        )
    }
    pub fn unavailable(&self, id: u64, tool: Tool) -> bool {
        kind(tool).is_some_and(|k| self.failed.contains(&(id, k)))
    }
}

pub fn title(value: &str) -> String {
    let mut result = value.to_owned();
    if let Some(first) = result.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    result
}

pub(super) fn search(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    keys: Res<ButtonInput<KeyCode>>,
    library: Option<Res<Library>>,
    mut state: ResMut<Session>,
) {
    use bevy::input::keyboard::Key;
    if !state.picker.open || state.active().is_none() {
        events.clear();
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        state.picker.open = false;
        state.picker.inspect = None;
        events.clear();
        return;
    }
    let Some(lib) = library else {
        events.clear();
        return;
    };
    if events.is_empty() {
        return;
    }
    let mut query = state.picker.query.clone();
    for event in events.read().filter(|e| e.state.is_pressed()) {
        match &event.logical_key {
            Key::Backspace => {
                query.pop();
            }
            Key::Character(_) | Key::Space => {
                if let Some(text) = &event.text {
                    for c in text
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'))
                    {
                        if query.len() < 64 {
                            query.push(if c == '_' || c == '-' {
                                ' '
                            } else {
                                c.to_ascii_lowercase()
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if query != state.picker.query {
        let terms: Vec<_> = query.split_whitespace().collect();
        let mut hits = Vec::new();
        if !terms.is_empty() {
            hits.extend(
                lib.search_index
                    .iter()
                    .filter(|(id, _)| state.picker.allowed.as_ref().is_none_or(|ids| ids.contains(id)))
                    .filter(|(_, text)| terms.iter().all(|t| text.contains(t)))
                    .map(|(id, _)| *id),
            );
        }
        state.picker.query = query;
        state.picker.matches = hits;
        state.picker.page = 0;
    }
}

fn kind(tool: Tool) -> Option<BuildingKind> {
    match tool {
        Tool::Zone(z) => Some(BuildingKind::District(z)),
        Tool::Build(f) => Some(BuildingKind::Facility(f)),
        _ => None,
    }
}
pub(super) fn press(state: &mut Session, lib: &Library, action: Control) {
    let mayor = state.active().is_some_and(|r| r.owner);
    let site = state.active().and_then(|r| r.city.site.as_ref());
    let charter = site.is_some();
    if charter && matches!(action, Control::Automatic | Control::Group(_) | Control::Collection(_)) { return; }
    if matches!(action, Control::Toggle) && !state.picker.open {
        state.picker.allowed = site.map(|site| lib.search_index.iter().map(|(id,_)| *id)
            .filter(|id| city_planner_rules::frontier_city::planner::structure(*id).is_some_and(|s| s.available(site) && (mayor || !s.mayor))).collect());
    }
    let p = &mut state.picker;
    match action {
        Control::Close => {
            p.open = false;
            p.inspect = None;
        }
        Control::Turn(delta) => {
            if let Some((_, angle)) = &mut p.inspect {
                *angle = (*angle + if charter { 90 * delta.signum() } else { delta }).rem_euclid(360);
            }
        }
        Control::Toggle => p.open = !p.open,
        Control::ClearSearch => {
            p.query.clear();
            p.matches.clear();
            p.page = 0;
        }
        Control::Automatic => {
            p.selected = None;
            p.open = false;
        }
        Control::Collection(name) => {
            if let Some(group) = lib.collection(name) {
                p.group = Some(group);
                p.query.clear();
                p.matches.clear();
                p.page = 0;
            }
        }
        Control::Group(step) if !lib.groups.is_empty() => {
            p.query.clear();
            p.matches.clear();
            p.group = Some(
                (lib.group(p) as isize + isize::from(step)).rem_euclid(lib.groups.len() as isize)
                    as usize,
            );
            p.page = 0;
        }
        Control::Page(step) if !lib.groups.is_empty() => {
            let n = lib.visible(p).len().div_ceil(PAGE).max(1);
            p.page = (p.page as isize + isize::from(step)).rem_euclid(n as isize) as usize;
        }
        Control::Select(slot) => {
            p.inspect = lib
                .entry(p, slot)
                .map(|id| (id, (state.heading.round() as i32).rem_euclid(360)));
        }
        Control::Place => {
            if let Some((id, angle)) = p.inspect.take() {
                state.heading = if charter { ((angle as f32 / 90.).round() * 90.).rem_euclid(360.) } else { angle as f32 };
                p.selected = Some(id);
                p.open = false;
                if charter { state.tool = Tool::Build(city_planner_rules::frontier_city::Facility::Garden); } else if kind(state.tool).is_none() {
                    state.tool = Tool::Zone(Zone::Residential);
                }
                state.zone_brush = false;
                state.cancel_draft();
            }
        }
        _ => {}
    }
}

pub(super) fn load_selected(world: &mut World) {
    if !world.contains_resource::<Library>() {
        return;
    }
    world.resource_scope(|world, mut lib: Mut<Library>| {
        let state = world.resource::<Session>();
        let selected = state.picker.selected.zip(kind(state.tool));
        let row = state.active();
        let version = (row.map(|r| (r.id, r.revision)), selected);
        if lib.last != Some(version) {
            lib.last = Some(version);
            lib.wanted.clear();
            lib.wanted.extend(selected);
            if let Some(row) = row {
                let mut seen: HashSet<Key> = HashSet::from_iter(lib.wanted.iter().copied());
                lib.wanted.extend(
                    row.city
                        .plan
                        .buildings
                        .iter()
                        .filter_map(|b| b.appearance.map(|id| (id, b.kind)))
                        .filter(|key| seen.insert(*key)),
                );
            }
            world
                .resource_mut::<art::Art>()
                .custom
                .retain(|key, _| lib.wanted.contains(key));
        }
        if lib.worker.as_ref().is_some_and(|(_, w)| w.is_finished()) {
            let (key, worker) = lib.worker.take().unwrap();
            if let Ok((vfs, result)) = worker.join() {
                lib.archive = Some(vfs);
                if lib.wanted.contains(&key) {
                    let path = lib.paths[&key.0].clone();
                    let result = result.and_then(|(model, fit)| {
                        let mut models = install_prepared_catalog(
                            world,
                            BTreeMap::from([(path.clone(), model)]),
                        )?;
                        Ok((
                            models.remove(&path).ok_or("Exterior was not installed")?,
                            fit,
                        ))
                    });
                    match result {
                        Ok(model) => {
                            world.resource_mut::<art::Art>().custom.insert(key, model);
                            println!(
                                "FRONTIER_PLANET_EXTERIOR id={} role={:?} template={path}",
                                key.0, key.1
                            );
                            // Remove only instances that were waiting for this exterior.
                            let mut stale = Vec::new();
                            let mut survey = world.resource_mut::<Survey>();
                            survey.buildings.retain(|_, (e, b, _)| {
                                if b.appearance == Some(key.0) && b.kind == key.1 {
                                    stale.push(*e);
                                    false
                                } else {
                                    true
                                }
                            });
                            if !stale.is_empty() {
                                if let Some((_, rev)) = &mut survey.city {
                                    *rev = rev.wrapping_sub(1);
                                }
                            }
                            if let Some((_, e, _)) = survey.cursor.take() {
                                stale.push(e);
                            }
                            for entity in stale {
                                world.despawn(entity);
                            }
                        }
                        Err(e) => {
                            lib.failed.insert(key);
                            eprintln!("FRONTIER_PLANET_EXTERIOR_UNAVAILABLE {path} {e}");
                        }
                    }
                }
            }
        }
        if lib
            .inspection
            .as_ref()
            .is_some_and(|(_, job)| job.is_finished())
        {
            let (key, job) = lib.inspection.take().unwrap();
            if let Ok((archive, model, result)) = job.join() {
                lib.inspector_model = model;
                lib.archive = Some(archive);
                let image = result
                    .map(|image| world.resource_mut::<Assets<Image>>().add(image))
                    .map_err(|e| eprintln!("FRONTIER_INSPECTION_FAILED {e}"))
                    .ok();
                if image.is_some() {
                    println!("FRONTIER_INSPECTION id={} heading={}", key.0, key.1);
                }
                lib.detail = Some((key, image));
            }
        }
        if lib.worker.is_some() {
            return;
        }
        let art = world.resource::<art::Art>();
        let next = lib.wanted.iter().copied().find(|key| {
            lib.paths.contains_key(&key.0)
                && !lib.failed.contains(key)
                && !art.custom.contains_key(key)
        });
        if let Some(key) = next
            && let Some(mut archive) = lib.archive.take()
        {
            let path = lib.paths[&key.0].clone();
            let formats = bevy::image::CompressedImageFormats::from_features(
                world.resource::<RenderDevice>().features(),
            );
            lib.worker = Some((
                key,
                std::thread::spawn(move || {
                    let result = art::prepare_building(&mut archive, &path, key.1, None, formats);
                    (archive, result)
                }),
            ));
        }
        let picker = &world.resource::<Session>().picker;
        if picker.open {
            if let Some(key) = picker.inspect
                && lib.detail.as_ref().is_none_or(|(loaded, _)| *loaded != key)
                && let Some(mut archive) = lib.archive.take()
            {
                let path = lib.paths[&key.0].clone();
                let mut model = lib.inspector_model.take();
                lib.inspection = Some((
                    key,
                    std::thread::spawn(move || {
                        let result =
                            super::preview_mesh::turned(&mut archive, &path, key, &mut model);
                        (archive, model, result)
                    }),
                ));
            }
            let missing = (0..PAGE)
                .filter_map(|slot| lib.entry(picker, slot))
                .find(|id| lib.packed.contains_key(id) && !lib.portraits.contains_key(id));
            if let Some(id) = missing {
                let image = lib.packed[&id].image();
                let handle = world.resource_mut::<Assets<Image>>().add(image);
                lib.portraits.insert(id, handle);
                lib.portrait_order.push_back(id);
                if lib.portrait_order.len() > 96 {
                    let evicted = lib.portrait_order.pop_front().unwrap();
                    lib.portraits.remove(&evicted);
                }
            }
        }
    });
}
