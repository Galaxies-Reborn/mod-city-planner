//! Frontier Municipal, a standalone Bevy presentation for the city realm.
mod planner;
mod art;
mod hud;
mod network;
mod placement;
mod catalog;
mod city_library;
mod thumbnail;
mod preview_mesh;
pub(crate) mod visit;
mod streets;
mod driver;
#[cfg(windows)]
mod scheduling;

use poc_client::frontend::{client_control, desktop_settings};
use poc_client::visuals::{self, FixedLightView, Tuning};
use bevy::{
    app::AppExit,
    clipboard::Clipboard,
    input::mouse::AccumulatedMouseScroll,
    pbr::MaterialPlugin,
    prelude::*,
    render::{RenderPlugin, renderer::RenderDevice, settings::RenderCreation},
    ui::RelativeCursorPosition,
    window::PrimaryWindow,
};
use network::{Handoff, Network, Projection as CityProjection, Realm, Request, Standing};
use placement::{Cursor, Draft, Proposal, Step};
use city_planner_rules::frontier_city::career::Career;
use city_planner_rules::frontier_city::challenge::{SEASON, Tier};
use city_planner_rules::frontier_city::{Action, Settings, Tool, plan::{Building, Point, RoadShape}};
use std::{collections::{BTreeMap, VecDeque}, path::PathBuf, sync::Mutex, thread::JoinHandle};

#[derive(Resource)]
struct Session {
    root: PathBuf,
    retail: PathBuf,
    profile: String,
    realm: Realm,
    handoff: Option<Handoff>,
    defaults: Settings,
    cities: Vec<CityProjection>,
    selected: Option<u32>,
    identity: String,
    notice: String,
    connected: bool,
    next_poll: f64,
    planner:planner::Menu,
    walking: bool,
    imported: Option<visit::Kind>,
    auto: bool,
    next_day: f64,
    tool: Tool,
    preview_page: isize,
    picker: catalog::Picker,
    draft: Draft,
    heading: f32,
    clipping: bool,
    zone_brush: bool,
    brush_radius: f32,
    multiplayer_tools: bool,
    show_challenges: bool,
    standings: Vec<Standing>,
    discord_name: Option<String>,
    rank_tier: Tier,
    rank_discord: bool,
    guidance: String,
}

impl Session {
    fn open(visit:bool) -> Result<Self, String> {
        let root = std::env::current_dir().map_err(|e| e.to_string())?;
        let retail = std::env::var_os("SWG_NATIVE_CLIENT_ROOT").map(PathBuf::from)
             .filter(|path|path.is_absolute()).or_else(||{

                let bytes=std::fs::read(root.join(".local/content-packs/pre-cu.json")).ok()?;
                let json:serde_json::Value=serde_json::from_slice(bytes.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(&bytes)).ok()?;
                Some(PathBuf::from(json["source_root"].as_str()?)).filter(|p|p.is_absolute())
            }).ok_or("Select a prepared pre-CU content pack in SWG Config Tool.")?;
        let profile = std::env::var("SWG_CITY_PROFILE").unwrap_or_else(|_| "default".into());
        if profile.is_empty() || profile.len() > 32
            || !profile.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err("Invalid city identity slot.".into());
        }
        let defaults: Settings = std::env::var("SWG_CITY_DEFAULTS").ok().map(|raw| serde_json::from_str(&raw))
            .transpose().map_err(|_| "Invalid city defaults.")?.unwrap_or_default();
        defaults.validate()?;
        let realm = Realm::open()?;
        Ok(Self {
            root, retail, profile, realm, handoff: if visit {None}else{Handoff::read()}, defaults,
            cities: Vec::new(), selected: None, identity: String::new(),
            notice: "Connecting to the city realm...".into(), connected: false,
            planner:default(),walking:false, imported:None, next_poll: 0., auto: false, next_day: 0., tool: Tool::Road, preview_page: 0, picker: Default::default(),
            draft: Draft::Empty, heading: 0., clipping: false, zone_brush: true, brush_radius: 60.,
            multiplayer_tools: false, show_challenges: false, standings: Vec::new(), discord_name: None,
            rank_tier: Tier::Bronze, rank_discord: false, guidance: String::new(),
        })
    }

    fn active(&self) -> Option<&CityProjection> {
        let id = self.selected?;
        self.cities.iter().find(|row| row.id == id)
    }

    fn sandbox(&self, index: usize) -> Option<&CityProjection> {
        self.cities.iter().filter(|row| row.city.challenge.is_none()).nth(index)
    }

    fn challenge(&self, tier: Tier) -> Option<&CityProjection> {
        self.cities.iter().find(|row| row.owner && row.city.challenge.as_ref()
            .is_some_and(|run| run.season == SEASON && run.tier == tier))
    }

    fn open_city(&mut self, id: u32) {
        self.planner.open=false;self.picker.open = false;self.picker.inspect=None;self.walking=false;
        self.selected = Some(id);
        self.picker = Default::default();
        self.heading = 0.;
        self.tool = if self.active().is_some_and(|r| r.city.site.is_some()) { Tool::Move } else { Tool::Road };
        self.auto = false;
        self.clipping = false;
        self.cancel_draft();
    }

    fn cancel_draft(&mut self) {
        self.draft = Draft::Empty;
        self.guidance.clear();
    }

    fn rotate(&mut self, degrees: f32) {
        self.heading = (self.heading + degrees).rem_euclid(360.);
    }
}

#[derive(Resource, Default)]
struct ArtLoad {
    preparation: Mutex<Option<JoinHandle<Result<art::Prepared, String>>>>,
    status: Option<String>,
}

#[derive(Component)]
struct SurveyCamera;

#[derive(Component)]
struct CitySun;

#[derive(Resource)]
struct Survey {
    orbit:f32, pitch:f32,
    walker:visit::Walker,
    target: Vec3,
    meters: f32,
    terrain: Option<Entity>,
    grade_revision: u32,
    geometry_generation: u64,
    heightfield: Vec<f32>,
    city: Option<(u32, u32)>,
    buildings: BTreeMap<u32, (Entity, Building, bool)>,
    roads: BTreeMap<u32, RoadShape>,
    road_batches: BTreeMap<(i32,i32),(Entity,Vec<RoadShape>)>,
    cursor: Option<(Cursor, Entity, Proposal)>,
    brushing: bool,
    last_brush: Option<Point>,
    brush_queue: VecDeque<Point>,
    brush_mode: Option<(Tool, f32, bool)>,
}

impl Default for Survey {
    fn default() -> Self {
        Self {
            orbit:0.,pitch:1.045,walker:default(),target: Vec3::ZERO, meters: 520., terrain: None, grade_revision: 0, geometry_generation: 0, heightfield: Vec::new(), city: None,
            buildings: BTreeMap::new(), roads: BTreeMap::new(), road_batches: BTreeMap::new(), cursor: None,
            brushing: false, last_brush: None, brush_queue: VecDeque::new(), brush_mode: None,
        }
    }
}

pub fn import_saved(root: &std::path::Path, path: &std::path::Path) -> Result<PathBuf, String> { visit::import(root,path) }

pub fn run() -> AppExit {run_scene(None)}
pub fn import_charter(path:&std::path::Path)->AppExit{start(None,Some(path))}

pub fn run_scene(path:Option<&std::path::Path>) -> AppExit {
    start(path,None)
}
fn start(path:Option<&std::path::Path>,charter:Option<&std::path::Path>)->AppExit{
    let session = match Session::open(path.is_some()).and_then(|mut state|{
        if let Some(path)=path {visit::load(path,&mut state)?;}
        if let Some(file)=charter{state.planner.stage(planner::read_clipboard(Some(file.to_string_lossy().into_owned()))?)?;}
        Ok(state)
    }) {
        Ok(session) => session,
        Err(error) => {
            eprintln!("Frontier Municipal: {error}");
            return AppExit::error();
        }
    };
    // Keep the small interactive renderer responsive during background compilations.
    // Above-normal uses the regular Windows scheduler and leaves real-time classes alone.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass};
        SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
    }
    #[cfg(windows)]
    let _frame_thread = scheduling::Registration::current();
    let pool = poc_client::frontend::compute_threads(3);
    #[cfg(windows)]
    let pool = {
        let mut pool = pool;
        pool.task_pool_options.compute.on_thread_spawn = Some(std::sync::Arc::new(scheduling::register_worker));
        pool
    };
    let packaged = session.root.join("mods/city-planner");
    let assets = if packaged.join("shaders").is_dir() { packaged } else { session.root.join("assets") };
    // The debug launcher can hand the tested local city to a player in a
    // regular window. Input then belongs to the player, not the command driver.
    let interactive_playtest = cfg!(debug_assertions) && client_control::enabled()
        && std::env::var("SWG_CITY_INTERACTIVE_PLAYTEST").as_deref() == Ok("1");
    let controlled = client_control::enabled() && !interactive_playtest;
    let mut app = App::new();
    // Keep the city renderer's default instance builder and phase binning
    // paired. The exploration app configures its CPU path separately.
    let plugins = DefaultPlugins.build()
        // Leave headroom for render extraction and moving city traffic on busy hosts.
        .set(pool)
        .disable::<bevy::audio::AudioPlugin>()
        .set(AssetPlugin { file_path: assets.to_string_lossy().into_owned(), ..default() })
        .set(RenderPlugin {
            render_creation: RenderCreation::Automatic(poc_client::frontend::vulkan_settings().into()),
            ..default()
        })
        .set(WindowPlugin { primary_window: (!controlled).then(|| Window {
            focused: !interactive_playtest,
            title: "City Planner · Galaxies Reborn".into(),
            resolution: desktop_settings::resolution().into(),
            mode: desktop_settings::mode(),
            present_mode: desktop_settings::present_mode(),
            ..default()
        }), exit_condition: if controlled { bevy::window::ExitCondition::DontExit }
            else { bevy::window::ExitCondition::OnAllClosed }, ..default() });
    let plugins = if controlled { plugins.disable::<bevy::winit::WinitPlugin>() } else { plugins };
    app.add_plugins(plugins).add_plugins((
            poc_client::surface_initialization::InitialSurfacePlugin,
            poc_client::debug_window::frame_recorder(),
            MaterialPlugin::<poc_client::snapshot::native_surface::NativeSurfaceMaterial>::default(),
            poc_client::snapshot::native_classic::NativeLayeredPlugin,
        ))
        .insert_resource(ClearColor(Color::srgb(0.039, 0.061, 0.078)))
        .insert_resource(GlobalAmbientLight { color: Color::srgb(0.96, 0.89, 0.78), brightness: 140., ..default() })
        .insert_resource(session)
        .add_plugins(CityPlannerPlugin);
    #[cfg(windows)]
    if let Some(renderer) = app.get_sub_app_mut(bevy::render::RenderApp) {
        renderer.add_systems(bevy::render::RenderStartup, scheduling::register_render_thread);
    }
    if controlled {
        let measuring = std::env::var("SWG_PERF_WINDOWS").ok()
            .and_then(|value| value.parse::<usize>().ok()).is_some_and(|count| count > 0);
        let interval = if measuring { std::time::Duration::ZERO } else { std::time::Duration::from_millis(16) };
        app.add_plugins(bevy::app::ScheduleRunnerPlugin::run_loop(interval));
        client_control::install_at_size(&mut app, desktop_settings::resolution());
    }
    app.run()
}

/// Systems and presentation for the optional City Planner experience.
pub struct CityPlannerPlugin;
impl Plugin for CityPlannerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Network>()
            .init_resource::<ArtLoad>()
            .init_resource::<Survey>()
            .add_systems(Startup, setup)
            .add_systems(Update, (load_art, poll, buttons, catalog::search, catalog::load_selected, reconcile, camera, survey_input, tick).chain());
        planner::install(app);
        hud::install(app);
        thumbnail::install(app);
        streets::install(app);
        visuals::install_survey(app);
        app.add_systems(PostUpdate, city_lighting.run_if(resource_changed::<Tuning>));
    }
}

fn load_art(world: &mut World) {
    if world.resource::<ArtLoad>().status.is_some() { return; }
    let Some(device) = world.get_resource::<RenderDevice>() else { return };
    let formats = bevy::image::CompressedImageFormats::from_features(device.features());
    let retail = world.resource::<Session>().retail.clone();
    let mut load = world.resource_mut::<ArtLoad>();
    let handle = load.preparation.get_mut().unwrap();
    let Some(worker) = handle else {
        *handle = Some(std::thread::spawn(move || art::Prepared::load(&retail, formats)));
        return;
    };
    if !worker.is_finished() { return; }
    let result = handle.take().unwrap().join().unwrap_or_else(|_| Err("Retail archive worker stopped.".into()))
        .map(|prepared| prepared.install(world));
    let status = match result {
        Ok(art) => {
            println!("FRONTIER_CITY_CATALOG_READY unavailable={} loaded={}", art.missing, art.loaded());
            let message = if art.missing == 0 { "Retail catalog ready.".into() } else {
                format!("{} building models unavailable in this retail pack.", art.missing)
            };
            world.insert_resource(art);
            message
        }
        Err(error) => format!("Retail content unavailable: {error}"),
    };
    world.resource_mut::<ArtLoad>().status = Some(status);
}

fn poll(time: Res<Time>, mut state: ResMut<Session>, mut net: ResMut<Network>) {
    let now = time.elapsed_secs_f64();
    if let Some(result) = net.poll() {
        match result {
            Ok(reply) => {
                let first = !state.connected && state.identity.is_empty();
                state.connected = true;
                state.identity = reply.identity;
                if let Some(map) = reply.map {
                    let claims = map.ok();
                    if claims != state.planner.claims {
                        state.planner.claims = claims;
                        state.planner.refresh_markers();
                    }
                }
                state.cities = reply.cities;
                if let Some(rows) = reply.standings { state.standings = rows; }
                if let Some(display) = reply.discord { state.discord_name = display; }
                let created_city = reply.new_city.is_some() || reply.new_challenge.is_some();
                if let Some(name) = reply.new_city {
                    if let Some(id) = state.cities.iter().find(|row| row.owner && row.city.challenge.is_none()
                        && row.city.settings.name == name).or_else(|| state.sandbox(0)).map(|row| row.id) {
                        state.open_city(id);
                    }
                }
                if let Some(id) = reply.new_challenge.and_then(|tier| state.challenge(tier)).map(|row| row.id) { state.open_city(id); }
                if state.active().is_none() { state.selected = None; state.auto = false; }
                if state.active().and_then(|row| row.city.challenge.as_ref()).is_some_and(|run| run.result.is_some()) { state.auto = false; }
                if let Some(error) = reply.action_error {
                    state.notice = error;
                    state.auto = false;
                } else if reply.published {
                    state.rank_discord = true;
                    state.notice = "Score published to the Discord leaderboard.".into();
                } else if created_city || first || state.notice.starts_with("City realm") {
                    state.notice.clear();
                }
            }
            Err(error) => {
                state.connected = false;
                state.auto = false;
                state.notice = error;
                if state.planner.claims.take().is_some() { state.planner.refresh_markers(); }
            }
        }
        state.next_poll = now + if state.show_challenges && state.selected.is_none() { 4. } else { 1.2 };
    }
}

#[derive(Clone, Copy, Component)]
enum ButtonAction {
    Rimward, SiteMenu, Planet(usize), MapZoom, Rank(usize), FoundSite, Boundary, ExportCharter, ImportCharter,
    Walk, SaveScene(visit::Kind), Catalog(catalog::Control), Use(Tool), BrowseStyles(i8), Rotate(i16), ToggleClipping, CancelDraft, Advance, Auto, Export, Import, Cities,
    Open(usize), Create, Copy, Invite, Revoke, Career(Career),
    ToggleZoneBrush, BrushRadius(i16), ToggleMultiplayerTools,
    Challenges, Challenge(Tier), Restart(Tier), RankTier(Tier), RankScope, RefreshStandings, PublishChallenge,
}

fn setup(mut commands: Commands, mut fonts: ResMut<Assets<Font>>) {
    let exposure = bevy::camera::Exposure { ev100: 12.3 };
    let tonemapping = bevy::core_pipeline::tonemapping::Tonemapping::AcesFitted;
    commands.spawn((Camera3d::default(), SurveyCamera, bevy::camera::Hdr,
        FixedLightView { exposure, tonemapping }, exposure, tonemapping,
        Projection::Orthographic(OrthographicProjection { far: 5000., ..OrthographicProjection::default_3d() }),
        Transform::from_xyz(0., 760., 380.).looking_at(Vec3::ZERO, Vec3::Y), IsDefaultUiCamera));
    // The survey camera is about 936 m above its target along the view axis.
    // A single orthographic cascade covers the playable ground at every zoom.
    commands.spawn((CitySun, DirectionalLight { illuminance: 15000., ..default() },
        bevy::light::CascadeShadowConfigBuilder {
            num_cascades: 1, maximum_distance: 2500., ..default()
        }.build(),
        Transform::from_xyz(-6., 9., 4.).looking_at(Vec3::ZERO, Vec3::Y)));
    hud::spawn(&mut commands, &mut fonts);
}

fn city_lighting(tuning: Res<Tuning>, mut ambient: ResMut<GlobalAmbientLight>,
    mut suns: Query<&mut DirectionalLight, With<CitySun>>) {
    let enhanced = tuning.enabled();
    // Open desert sky supplies diffuse light to the sides away from the sun.
    (ambient.color, ambient.brightness) = if enhanced {
        (Color::srgb(0.90, 0.94, 1.0), tuning.get("city_ambient", 4800.).clamp(0., 20000.))
    } else {
        (Color::srgb(0.96, 0.89, 0.78), 140.)
    };
    for mut sun in &mut suns {
        sun.shadow_maps_enabled = enhanced && tuning.flag("terrain_shadows", true);
    }
}

fn send(net: &mut Network, state: &Session, request: Request) {
    net.submit(state.root.clone(), state.profile.clone(), state.realm.clone(), request);
}

fn buttons(
    time: Res<Time>, mut state: ResMut<Session>, mut net: ResMut<Network>,
    library: Option<Res<catalog::Library>>,
    buttons: Query<(&Interaction, &ButtonAction), Changed<Interaction>>,
    mut clipboard: Option<ResMut<Clipboard>>,
) {
    for (interaction, action) in &buttons {
        if *interaction != Interaction::Pressed { continue; }
        if state.imported.is_some(){continue;}
        let command = match *action {
            ButtonAction::Rimward if state.connected && !net.busy =>{
                if let Some(row)=state.cities.iter().find(|r|r.city.settings.name=="Rimward Crossing" && r.city.site.is_none()){let id=row.id;state.open_city(id);}
                else {let mut settings=state.defaults.clone();settings.name="Rimward Crossing".into();send(&mut net,&state,Request::Create(settings));} None
            }
            ButtonAction::SiteMenu=>{state.planner.reset();state.planner.open=!state.planner.open;state.show_challenges=false;None}
            ButtonAction::Planet(i) if !state.planner.importing()=>{state.planner.planet=i;state.planner.zoom_centre=None;state.planner.point=None;None}
            ButtonAction::MapZoom=>{
                if state.planner.zoom_centre.is_some(){state.planner.zoom_centre=None;}
                else if let Some(p)=state.planner.point {state.planner.zoom_centre=Some(p);}
                else {state.notice="Click a site on the planet map to inspect it.".into();}
                None
            }
            ButtonAction::Rank(i) if !state.planner.importing()=>{state.planner.rank=i;None}
            ButtonAction::Boundary=>{state.planner.barrier=!state.planner.barrier;None}
            ButtonAction::FoundSite if state.connected && !net.busy=>{
                match state.planner.charter(){Ok(c)=>send(&mut net,&state,Request::Charter(c)),Err(e)=>state.notice=e} None
            }
            ButtonAction::ExportCharter=>{state.notice=planner::export(&state).unwrap_or_else(|e|e);None}
            ButtonAction::ImportCharter if state.connected && !net.busy=>{
                match planner::read_clipboard(clipboard.as_mut().and_then(|c|c.fetch_text().poll_result().and_then(Result::ok))){
                    Ok(c)=>{if let Err(e)=state.planner.stage(c){state.notice=e;}},Err(e)=>state.notice=e
                } None
            }
            ButtonAction::Walk=>{state.walking=!state.walking;state.picker.open=false;state.cancel_draft();None}
            ButtonAction::SaveScene(kind)=>{state.notice=match visit::save(&state,kind){
                Ok(path)=>format!("Saved {} in .local/saved-cities",path.file_name().unwrap_or_default().to_string_lossy()),
                Err(error)=>error
            };None}
            ButtonAction::Catalog(control) => {
                if let Some(library) = library.as_deref() { catalog::press(&mut state, library, control); }
                None
            }
            ButtonAction::Use(tool) => {
                if state.tool != tool { state.preview_page = 0; }
                state.tool = tool; state.cancel_draft(); None
            }
            ButtonAction::BrowseStyles(step) => {
                state.preview_page = state.preview_page.wrapping_add(isize::from(step));
                None
            }
            ButtonAction::Rotate(delta) => { state.rotate(f32::from(delta)); None }
            ButtonAction::ToggleZoneBrush => { state.zone_brush = !state.zone_brush; if state.zone_brush { state.picker.selected = None; } state.cancel_draft(); None }
            ButtonAction::ToggleMultiplayerTools => { state.multiplayer_tools = !state.multiplayer_tools; None }
            ButtonAction::BrushRadius(delta) => {
                use city_planner_rules::frontier_city::zoning::{MAX_RADIUS, MIN_RADIUS};
                state.brush_radius = (state.brush_radius + f32::from(delta)).clamp(MIN_RADIUS, MAX_RADIUS);
                None
            }
            ButtonAction::ToggleClipping if state.active().is_some_and(|row| row.city.challenge.is_none()) => {
                state.clipping = !state.clipping;
                state.notice = if state.clipping { "Clipping enabled for your placements.".into() } else { String::new() };
                None
            }
            ButtonAction::CancelDraft => { state.cancel_draft(); None }
            ButtonAction::Cities => {
                state.selected = None; state.auto = false; state.show_challenges = false; state.cancel_draft(); None
            }
            ButtonAction::Open(index) => {
                if let Some(id) = state.sandbox(index).map(|row| row.id) { state.open_city(id); }
                state.notice.clear();
                None
            }
            ButtonAction::Challenges => {
                if let Some(tier) = state.active().and_then(|row| row.city.challenge.as_ref()).map(|run| run.tier) {
                    state.rank_tier = tier;
                }
                state.show_challenges = state.selected.is_some() || !state.show_challenges;
                state.selected = None;
                state.auto = false;
                state.cancel_draft();
                if state.show_challenges && !net.busy { send(&mut net, &state, Request::Standings); }
                None
            }
            ButtonAction::Challenge(tier) if state.connected => {
                state.rank_tier = tier;
                if let Some(id) = state.challenge(tier).map(|row| row.id) {
                    state.open_city(id);
                    state.notice.clear();
                } else if !net.busy { send(&mut net, &state, Request::StartChallenge(tier)); }
                None
            }
            ButtonAction::Restart(tier) if state.connected && !net.busy => {
                send(&mut net, &state, Request::StartChallenge(tier)); None
            }
            ButtonAction::RankTier(tier) => { state.rank_tier = tier; None }
            ButtonAction::RankScope => { state.rank_discord = !state.rank_discord; None }
            ButtonAction::RefreshStandings if state.connected && !net.busy => {
                send(&mut net, &state, Request::Standings); None
            }
            ButtonAction::PublishChallenge if state.connected && !net.busy => {
                if let Some(id) = state.selected { send(&mut net, &state, Request::PublishChallenge(id)); }
                None
            }
            ButtonAction::Create if state.connected && !net.busy => {
                send(&mut net, &state, Request::Create(state.defaults.clone()));
                state.notice = "Founding settlement...".into();
                None
            }
            ButtonAction::Copy if !state.identity.is_empty() => {
                state.notice = if clipboard.as_mut().is_some_and(|clipboard| clipboard.set_text(&state.identity).is_ok()) {
                    "Builder identity copied.".into()
                } else { format!("Builder identity: {}", state.identity) };
                None
            }
            ButtonAction::Auto if state.connected => {
                state.auto = !state.auto;
                state.next_day = time.elapsed_secs_f64() + 2.5;
                None
            }
            ButtonAction::Advance => Some(Action::Advance),
            ButtonAction::Career(career) => Some(Action::ChooseCareer { career }),
            ButtonAction::Export => Some(Action::Export),
            ButtonAction::Import => Some(Action::Import),
            ButtonAction::Invite | ButtonAction::Revoke => {
                match clipboard.as_mut().and_then(|clipboard| clipboard.fetch_text().poll_result()).and_then(Result::ok)
                    .map(|text| text.trim().to_owned())
                    .filter(|text| text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())) {
                    Some(identity) if matches!(action, ButtonAction::Invite) => Some(Action::Invite { identity }),
                    Some(identity) => Some(Action::Revoke { identity }),
                    None => { state.notice = "Copy the player's 64-character builder identity first.".into(); None }
                }
            }
            _ => None,
        };
        if let Some(command) = command { act(&mut state, &mut net, command); }
    }
}

fn act(state: &mut Session, net: &mut Network, action: Action) -> bool {
    if !state.connected || net.busy { return false; }
    if let Some(row) = state.active() {
        if let Some(error) = row.city.challenge.as_ref().and_then(|run| run.allow(&action).err()) {
            state.notice = error;
            return false;
        }
        send(net, state, Request::Act(row.id, row.revision, action));
        state.notice.clear();
        return true;
    }
    false
}

fn reconcile(
    mut commands: Commands, mut survey: ResMut<Survey>, state: Res<Session>, art: Option<Res<art::Art>>, ground:Res<planner::Ground>,mut mats:ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let row = state.active();
    let target = row.map(|row| (row.id, row.revision));
    let Some(art) = art else { return };
    if row.is_some_and(|r|r.city.site.is_some() && r.city.native_ground.is_none()) {return;}
    if survey.city == target { return; }
    let switched = survey.city.map(|c| c.0) != target.map(|c| c.0);
    if switched || row.is_some_and(|r| r.city.landscape.grade_revision != survey.grade_revision) {
        survey.brushing = false;
        survey.last_brush = None;
        survey.brush_queue.clear();
        if let Some(terrain) = survey.terrain.take() { commands.entity(terrain).despawn(); }
        // A grade edit affects triangles in the four cells adjoining each edited vertex.
        let mut low = Vec2::splat(f32::INFINITY);
        let mut high = Vec2::splat(f32::NEG_INFINITY);
        if !switched && let Some(row) = row {
            let width = row.city.settings.width;
            let stride = usize::from(width) + 1;
            let metres = city_planner_rules::frontier_city::LOT_METRES;
            for z in 0..=width { for x in 0..=width {
                if survey.heightfield[usize::from(z)*stride + usize::from(x)] != row.city.height(x,z) as f32 {
                    let vertex = Vec2::new(f32::from(x), f32::from(z)) * metres;
                    low = low.min(vertex - Vec2::splat(metres));
                    high = high.max(vertex + Vec2::splat(metres));
                }
            }}
        }
        let outside = |min: Vec2, max: Vec2| !switched && (max.cmplt(low).any() || min.cmpgt(high).any());
        survey.buildings.retain(|_, (entity, b, _)| {
            let reach = Vec2::splat(Vec2::from_array(b.kind.dimensions()).length() * 0.5);
            let keep = outside(b.pose.at.vector() - reach, b.pose.at.vector() + reach);
            if !keep { commands.entity(*entity).despawn(); }
            keep
        });
        survey.road_batches.retain(|_, (entity, shapes)| {
            let keep = shapes.iter().all(|shape| {
                let (a, b, c) = (shape.start.vector(), shape.control.vector(), shape.end.vector());
                let pad = Vec2::splat(city_planner_rules::frontier_city::plan::ROAD_HALF);
                outside(a.min(b).min(c) - pad, a.max(b).max(c) + pad)
            });
            if !keep { commands.entity(*entity).despawn(); }
            keep
        });
        survey.roads.clear();
        if let Some((_, entity, _)) = survey.cursor.take() { commands.entity(entity).despawn(); }
        if let Some(row) = row {
            let city = &row.city;
            survey.terrain = Some(if city.site.is_some(){planner::spawn_ground(city,&ground,&mut meshes,&mut mats,&mut commands)}else{art::ground(city, &art, &mut meshes, &mut commands)});
            survey.grade_revision = city.landscape.grade_revision;
            let width = city.settings.width;
            survey.heightfield = (0..=width).flat_map(|z| (0..=width).map(move |x| city.height(x,z) as f32)).collect();
            if switched {
                let width = city.extent();
                survey.target = if city.site.is_some(){Vec3::new(576.,city.surface_height(Point::new(576.,576.)),576.)}else{Vec3::new(width / 2. + 32., 0., width - 225.)};
                survey.orbit=0.; survey.pitch=1.045;survey.meters = 475.;
            }
        }
    }
    survey.city = target;
    let Some(row) = row else { return };
    let city = &row.city;
    let plan = &city.plan;
    // Census and treasury revisions usually leave every visible object in place.
    if survey.roads.len() == plan.roads.len() && survey.buildings.len() == plan.buildings.len()
        && plan.roads.iter().all(|r| survey.roads.get(&r.id) == Some(&r.shape))
        && plan.buildings.iter().all(|b| survey.buildings.get(&b.id).is_some_and(|(_, old, _)| old == b))
    { return; }
    survey.geometry_generation = survey.geometry_generation.wrapping_add(1);
    let mut batches = BTreeMap::<_, Vec<_>>::new();
    survey.roads.clear();
    for road in &plan.roads {
        let shape = road.shape;
        let middle = (shape.start.vector() + 2.0 * shape.control.vector() + shape.end.vector()) * 0.25;
        let key = ((middle.x / 192.0).floor() as i32, (middle.y / 192.0).floor() as i32);
        batches.entry(key).or_default().push(shape);
        survey.roads.insert(road.id, shape);
    }
    survey.road_batches.retain(|key, (entity, shapes)| {
        let keep = batches.get(key) == Some(shapes);
        if !keep { commands.entity(*entity).despawn(); }
        keep
    });
    for (key, shapes) in batches {
        survey.road_batches.entry(key).or_insert_with(|| {
            (art::roads(city, &shapes, &art, &mut meshes, &mut commands), shapes)
        });
    }
    let access = plan.access(city.entrance());
    survey.buildings.retain(|id, (entity, _, _)| {
        let retain = plan.buildings.iter().any(|building| building.id == *id);
        if !retain { commands.entity(*entity).despawn(); }
        retain
    });
    for (&building, online) in plan.buildings.iter().zip(access) {
        if let Some(&(entity, old, was_online)) = survey.buildings.get(&building.id) {
            if old == building && was_online == online { continue; }
            commands.entity(entity).despawn();
        }
        let entity = art::building(city, building, online, &art, &mut meshes, &mut commands);
        survey.buildings.insert(building.id, (entity, building, online));
    }
}

fn camera(
    time: Res<Time>, keys: Res<ButtonInput<KeyCode>>, scroll: Res<AccumulatedMouseScroll>,
    state: Res<Session>, mut survey: ResMut<Survey>,
    mut cameras: Query<(&mut Transform, &mut bevy::camera::Projection,&mut Camera), With<SurveyCamera>>,
    pointer: Query<&RelativeCursorPosition>,
    mut panels: Query<(&RelativeCursorPosition, &mut ScrollPosition), With<hud::ScrollPanel>>,
) {
    let wheel = scroll.delta.y;
    if wheel != 0. {
        for (cursor, mut position) in &mut panels {
            if cursor.cursor_over() {
                position.0.y = (position.0.y - wheel * 38.).max(0.);
            }
        }
    }
    if state.picker.open {return;}
    let Some(row) = state.active() else { return };
    let Ok((mut transform, mut projection,mut camera)) = cameras.single_mut() else { return };
    if state.walking {
        if survey.city.map(|(id,_)|id)!=Some(row.id){return;}
        if !matches!(&*projection,Projection::Perspective(_)){camera.clear_color=bevy::camera::ClearColorConfig::Custom(Color::srgb(0.62,0.75,0.84));}
        visit::walk(&row.city,&mut survey,&keys,time.delta_secs(),&mut transform,&mut projection);return;
    }
    survey.walker=default();
    if !matches!(&*projection,Projection::Orthographic(_)){
        camera.clear_color=bevy::camera::ClearColorConfig::Default;
        *projection=Projection::Orthographic(OrthographicProjection{far:5000.,..OrthographicProjection::default_3d()});
    }
    let axis = |positive, negative| f32::from(u8::from(keys.any_pressed(positive))) - f32::from(u8::from(keys.any_pressed(negative)));
    let dx = axis([KeyCode::KeyD, KeyCode::ArrowRight], [KeyCode::KeyA, KeyCode::ArrowLeft]);
    let dz = axis([KeyCode::KeyS, KeyCode::ArrowDown], [KeyCode::KeyW, KeyCode::ArrowUp]);
    let metres = survey.meters;
    let charter=row.city.site.is_some();
    let dt=time.delta_secs();
    if charter{
        let yaw=f32::from(keys.pressed(KeyCode::KeyL) as u8)-f32::from(keys.pressed(KeyCode::KeyJ) as u8);
        let tilt=f32::from(keys.pressed(KeyCode::KeyI) as u8)-f32::from(keys.pressed(KeyCode::KeyK) as u8);
        survey.orbit+=yaw*dt; survey.pitch=(survey.pitch+tilt*dt).clamp(0.26,1.53);
    }
    let rotation=Quat::from_rotation_y(survey.orbit);
    survey.target += rotation*Vec3::new(dx, 0., dz) * (metres * 0.8 * dt);
    let width = row.city.extent();
    survey.target = survey.target.clamp(Vec3::splat(-120.), Vec3::splat(width + 120.));
    if charter{survey.target.y=row.city.surface_height(Point::new(survey.target.x,survey.target.z));}
    if wheel != 0. && !pointer.iter().any(RelativeCursorPosition::cursor_over) {
        survey.meters = (survey.meters * (-wheel * 0.12).exp()).clamp(170., width * 1.3);
    }
    let scale = bevy::camera::ScalingMode::FixedVertical { viewport_height: survey.meters };
    if let Projection::Orthographic(ortho) = &*projection && !matches!(ortho.scaling_mode, bevy::camera::ScalingMode::FixedVertical { viewport_height } if viewport_height == survey.meters)
        && let Projection::Orthographic(ortho) = &mut *projection {
        ortho.scaling_mode = scale;
    }
    let offset=if charter{rotation*Vec3::new(0.,survey.pitch.sin(),survey.pitch.cos())*940.}else{Vec3::new(0.,810.,470.)};
    transform.set_if_neq(Transform::from_translation(survey.target + offset).looking_at(survey.target, Vec3::Y));
}

fn hovered(city: &city_planner_rules::frontier_city::City, heights: &[f32], ray: Ray3d) -> Option<Point> {
    // Pick against the same two triangles per cell as the rendered terrain.
    let width = usize::from(city.settings.width);
    let stride = width + 1;
    let metres = city_planner_rules::frontier_city::LOT_METRES;
    if city.site.is_some() {return planner::ground_hit(city,ray);}
    for height in (0..=72).rev().map(|height| height as f32) {
        let position = ray.get_point((height - ray.origin.y) / ray.direction.y);
        let at = Point::new(position.x, position.z);
        if !at.inside(city.extent()) { continue; }
        let (x,z) = (at.x / metres, at.z / metres);
        let (i,j) = ((x as usize).min(width-1), (z as usize).min(width-1));
        let (u,v) = (x-i as f32,z-j as f32);
        let n = j*stride+i;
        let (a,b,c,d) = (heights[n],heights[n+1],heights[n+stride],heights[n+stride+1]);
        let surface = if u+v <= 1. { a+(b-a)*u+(c-a)*v } else { d+(c-d)*(1.-u)+(b-d)*(1.-v) };
        if height <= surface {
            return Some(Point::new((at.x * 4.).round() / 4., (at.z * 4.).round() / 4.));
        }
    }
    None
}

fn survey_input(
    mut commands: Commands, windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<SurveyCamera>>,
    art: Option<Res<art::Art>>, mut meshes: ResMut<Assets<Mesh>>,
    mut survey: ResMut<Survey>, mouse: Res<ButtonInput<MouseButton>>, keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>, mut state: ResMut<Session>, mut net: ResMut<Network>,
    pointer: Query<&RelativeCursorPosition>,
    worlds: Res<Assets<WorldAsset>>, mut ghost: Local<art::GhostCache>,
    mut terrain_hit: Local<Option<((u32, u64, u8, u32, Ray3d), Option<Point>)>>,
) {
    if state.picker.open || state.walking {
        survey.brushing=false;survey.brush_queue.clear();
        if let Some((_,entity,_))=survey.cursor.take(){commands.entity(entity).despawn();}
        return;
    }
    let turn = i8::from(keys.pressed(KeyCode::KeyE)) - i8::from(keys.pressed(KeyCode::KeyQ));
    if state.active().is_some_and(|r| r.city.site.is_some()) {
        let step = i8::from(keys.just_pressed(KeyCode::KeyE)) - i8::from(keys.just_pressed(KeyCode::KeyQ));
        if step != 0 { state.rotate(f32::from(step) * 90.); }
    } else if turn != 0 { state.rotate(f32::from(turn) * 90. * time.delta_secs()); }
    if keys.just_pressed(KeyCode::Escape) || mouse.just_pressed(MouseButton::Right) {
        state.cancel_draft();
        survey.brushing = false;
        survey.brush_queue.clear();
    }
    let target = state.active().filter(|row| survey.city.is_some()
        && row.city.challenge.as_ref().is_none_or(|run| run.result.is_none())).and_then(|row| {
        if pointer.iter().any(RelativeCursorPosition::cursor_over) { return None; }
        let cursor = windows.single().ok()?.cursor_position()?;
        let (camera, transform) = cameras.single().ok()?;
        let ray = camera.viewport_to_world(transform, cursor).ok()?;
        let key = (row.id, row.city.seed, row.city.settings.width, row.city.landscape.grade_revision, ray);
        if terrain_hit.as_ref().is_none_or(|(previous, _)| *previous != key) {
            *terrain_hit = Some((key, hovered(&row.city, &survey.heightfield, ray)));
        }
        let at = terrain_hit.as_ref()?.1?;
        Some(Cursor { at, appearance: state.picker.selected, tool: state.tool, draft: state.draft, heading: state.heading,
            clipping: state.clipping, snap: !keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]),
            brush_radius: (state.zone_brush && matches!(state.tool, Tool::Zone(_))).then_some(state.brush_radius),
            revision: row.revision })
    });
    let mode = (state.zone_brush && matches!(state.tool, Tool::Zone(_)))
        .then_some((state.tool, state.brush_radius, state.clipping));
    if survey.brush_mode != mode || !state.connected {
        survey.brush_mode = mode;
        survey.brushing = false;
        survey.last_brush = None;
        survey.brush_queue.clear();
    }
    if mouse.just_pressed(MouseButton::Left) && state.connected {
        survey.brushing = target.is_some_and(|cursor| cursor.brush_radius.is_some());
        survey.last_brush = None;
    }
    if !mouse.pressed(MouseButton::Left) { survey.brushing = false; }
    if survey.brushing {
        if let Some(cursor) = target {
            let spacing = state.brush_radius * 0.4;
            let at = cursor.at.vector();
            let mut from = survey.last_brush.unwrap_or(cursor.at).vector();
            if survey.last_brush.is_none() {
                survey.brush_queue.push_back(cursor.at);
                survey.last_brush = Some(cursor.at);
            }
            while from.distance_squared(at) >= spacing * spacing && survey.brush_queue.len() < 64 {
                from += (at - from).normalize_or_zero() * spacing;
                let stamp = Point::new(from.x, from.y);
                survey.brush_queue.push_back(stamp);
                survey.last_brush = Some(stamp);
            }
        } else {
            survey.last_brush = None;
        }
    }
    if survey.cursor.as_ref().map(|(cursor, ..)| *cursor) != target {
        if let Some((_, entity, _)) = survey.cursor.take() { commands.entity(entity).despawn(); }
        let mut guidance = String::new();
        if let Some((cursor, art)) = target.zip(art.as_deref()) {
            let city = &state.active().unwrap().city;
            let mut proposal = cursor.propose(city);
            if let art::Preview::Building(kind, _) = proposal.preview
                && matches!(cursor.tool, Tool::Zone(_) | Tool::Build(_)) && cursor.draft == Draft::Empty && let Some(id) = cursor.appearance
                && !art.custom.contains_key(&(id,kind)) {
                proposal.outcome = Err("Waiting for this building exterior. Choose another if unavailable.".into());
            }
            guidance = proposal.outcome.as_ref().err().or(proposal.hint.as_ref()).cloned().unwrap_or_default();
            let entity = art::preview(city, &proposal.preview, match cursor.draft { Draft::Building(b) => b.appearance, _ => cursor.appearance }, proposal.outcome.is_ok(), cursor.clipping, art, &mut meshes, &mut commands);
            if let art::Preview::Building(kind, pose) = proposal.preview {
                let building = match (cursor.draft,cursor.tool) {
                    (Draft::Building(b), Tool::Move) => Some(Building{pose,..b}),
                    (_, Tool::Build(_) | Tool::Zone(_)) => Some(Building{id:city.plan.next_object_id(),kind,pose,tier:1,appearance:cursor.appearance}),
                    _ => None,
                };
                if let Some(building)=building {
                    ghost.building(city,building,proposal.outcome.is_ok(),cursor.clipping,art,&worlds,entity,&mut commands);
                }
            }
            survey.cursor = Some((cursor, entity, proposal));
        }
        if state.guidance != guidance { state.guidance = guidance; }
    }
    if mouse.just_pressed(MouseButton::Left) && let Some((cursor, _, proposal)) = &survey.cursor {
        match &proposal.outcome {
            Ok(Step::Draft(draft)) => {
                let draft = *draft;
                if let Draft::Building(building) = draft { state.heading = building.pose.heading; }
                state.draft = draft;
                state.notice.clear();
            }
            Ok(Step::Submit(action)) if cursor.brush_radius.is_none() => {
                if act(&mut state, &mut net, action.clone()) {
                    state.cancel_draft();
                } else if state.connected {
                    state.notice = "Waiting for the city. Click again when it is ready.".into();
                }
            }
            Err(reason) => state.notice = reason.clone(),
            Ok(Step::Ignore | Step::Submit(_)) => (),
        }
    }
    if !net.busy && let Some((Tool::Zone(zone), radius, allow_overlap)) = mode {
        while let Some(centre) = survey.brush_queue.pop_front() {
            let Some(row) = state.active() else { break };
            if row.city.preview_zone(zone, centre, radius, allow_overlap).is_ok() {
                act(&mut state, &mut net, Action::ZoneCircle { zone, centre, radius, allow_overlap });
                break;
            }
        }
    }
}
fn tick(time:Res<Time>,mut state:ResMut<Session>,mut net:ResMut<Network>){
    if state.imported.is_some(){return;}
    let now = time.elapsed_secs_f64();
    if !net.busy && state.auto && now >= state.next_day {
        state.next_day = now + 2.5;
        act(&mut state, &mut net, Action::Advance);
    }
    if !net.busy && now >= state.next_poll {
        let request = if let Some(handoff) = state.handoff.take() { Request::LinkDiscord(handoff) }
            else if state.selected.is_none() && state.show_challenges { Request::Standings }
            else if state.selected.is_none() && state.planner.open { Request::Map }
            else { Request::Read };
        send(&mut net, &state, request);
    }
}
