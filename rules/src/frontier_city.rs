//! Terrain and simulation shared by the Frontier Municipal client and authority.
#[path = "frontier_city_plan.rs"]
pub mod plan;
#[path = "frontier_city_career.rs"]
pub mod career;
#[path = "frontier_city_zoning.rs"]
pub mod zoning;
#[path = "frontier_city_challenge.rs"]
pub mod challenge;

#[path = "frontier_city_planner.rs"]
pub mod planner;
use serde::{Deserialize, Serialize};
use plan::{BuildingKind, MAX_BUILDINGS, MAX_ROADS, Plan, Point, Pose, RoadShape};

#[path = "frontier_city_landscape.rs"]
pub mod landscape;
pub use landscape::{Landscape, LandscapeTool};

pub const LOT_METRES: f32 = 48.;
pub const MAX_CITIES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Residential,
    Commercial,
    Industrial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Facility {
    Moisture,
    Power,
    Clinic,
    Militia,
    Trade,
    Garden,
}

impl Facility {
    pub const ALL: [Self; 6] = [Self::Moisture, Self::Power, Self::Clinic, Self::Militia, Self::Trade, Self::Garden];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Moisture => "Moisture farm",
            Self::Power => "Power station",
            Self::Clinic => "Medical center",
            Self::Militia => "Militia post",
            Self::Trade => "Trade depot",
            Self::Garden => "Garden",
        }
    }

    pub const fn cost(self) -> i64 {
        match self {
            Self::Moisture => 450,
            Self::Power => 550,
            Self::Clinic => 650,
            Self::Militia => 750,
            Self::Trade => 900,
            Self::Garden => 80,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lot {
    #[default]
    Empty,
    Road,
    Zone { zone: Zone, tier: u8 },
    Facility(Facility),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Threat {
    Peaceful,
    Standard,
    Hostile,
}

impl Threat {
    pub fn raid_interval(self) -> Option<u32> {
        match self {
            Self::Peaceful => None,
            Self::Standard => Some(8),
            Self::Hostile => Some(5),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub name: String,
    pub seed: String,
    pub width: u8,
    pub threat: Threat,
}

impl Default for Settings {
    fn default() -> Self {
        Self { name: "Dustfall".into(), seed: String::new(), width: 24, threat: Threat::Standard }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.len() > 48 || self.name != self.name.trim()
            || self.name.chars().any(char::is_control) || !matches!(self.width, 24 | 32)
            || (!self.seed.is_empty()
                && (self.seed.len() > 16 || !self.seed.bytes().all(|byte| byte.is_ascii_hexdigit())))
        {
            return Err("Use a city name of up to 48 bytes, a hexadecimal seed, and a supported map size.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Road,
    Landscape(LandscapeTool),
    Curve,
    Zone(Zone),
    Build(Facility),
    Clear,
    Move,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    ChooseCareer { career: career::Career },
    Paint { x: u8, z: u8, tool: Tool },
    Build { kind: BuildingKind, pose: Pose, allow_overlap: bool, #[serde(default)] appearance: Option<u64> },
    Landscape { tool: LandscapeTool, at: Point },
    ZoneCircle { zone: Zone, centre: Point, radius: f32, allow_overlap: bool },
    MoveBuilding { id: u32, pose: Pose, allow_overlap: bool },
    Road { shape: RoadShape, allow_overlap: bool },
    ReshapeRoad { id: u32, control: Point, allow_overlap: bool },
    Clear { id: u32 },
    Advance,
    Export,
    Import,
    Invite { identity: String },
    Revoke { identity: String },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Census {
    pub population: u32,
    pub jobs: u32,
    pub housing: u32,
    pub water: u32,
    pub power: u32,
    pub utility_demand: u32,
    pub clinics: u32,
    pub militia: u32,
    pub depots: u32,
    #[serde(default)]
    pub gardens: u32,
    pub net: i64,
}

#[derive(Debug, Default)]
pub struct DayOutcome {
    /// Industrial project IDs that actually added cargo on this turn.
    pub shipments: Vec<u32>,
    pub repelled_raid: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct City {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub site: Option<planner::Site>,
    #[serde(skip)]
    pub native_ground: Option<std::sync::Arc<Vec<f32>>> ,
    pub settings: Settings,
    pub seed: u64,
    pub day: u32,
    pub credits: i64,
    pub cargo: u32,
    pub raid: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lots: Vec<Lot>,
    #[serde(default)]
    pub plan: Plan,
    #[serde(default)]
    pub landscape: Landscape,
    #[serde(default)]
    pub first_charter: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub challenge: Option<challenge::Run>,
    pub census: Census,
    pub bulletin: String,
}

impl City {
    pub fn new(settings: Settings, seed: u64) -> Result<Self, String> {
        settings.validate()?;
        Ok(Self {
            site:None,native_ground:None,settings, seed, day: 0, credits: 7000, cargo: 0, raid: 0,
            lots: Vec::new(), plan: Plan::default(), landscape: Landscape::default(), first_charter: false, challenge: None, census: Census::default(),
            bulletin: "Start a road at the cyan regional entrance to connect your settlement.".into(),
        })
    }

    pub fn index(&self, x: u8, z: u8) -> usize {
        usize::from(z) * usize::from(self.settings.width) + usize::from(x)
    }

    pub fn gate(&self) -> (u8, u8) {
        (self.settings.width / 2, self.settings.width - 1)
    }

    /// Heights are integer metres, with a buildable lowland at the landing approach.
    pub fn height(&self, x: u8, z: u8) -> i32 {
        let delta = self.landscape.delta(x, z);
        let width = i32::from(self.settings.width);
        let (x, z) = (i32::from(x), i32::from(z));
        let distance = (x - width / 2).abs() + (width - z) / 3;
        let broad = self.noise(x, z, 8, 0);
        let hills = self.noise(x, z, 4, 1);
        delta + 4 + ((broad * 46 + hills * 18) * (distance - 3).clamp(0, 10)) / 10_000
    }

    fn noise(&self, x: i32, z: i32, scale: i32, layer: u64) -> i32 {
        let sample = |x: i32, z: i32| {
            (mix(self.seed ^ ((x as u64) << 40) ^ ((z as u64) << 16) ^ layer) % 1000) as i32
        };
        let (a, b) = (x / scale, z / scale);
        let (s, t) = (x % scale, z % scale);
        let south = sample(a, b) * (scale - s) + sample(a + 1, b) * s;
        let north = sample(a, b + 1) * (scale - s) + sample(a + 1, b + 1) * s;
        (south * (scale - t) + north * t) / (scale * scale)
    }

    pub fn grade(&self, x: u8, z: u8) -> [i32; 4] {
        [self.height(x, z), self.height(x + 1, z), self.height(x, z + 1), self.height(x + 1, z + 1)]
    }

    pub fn extent(&self) -> f32 { f32::from(self.settings.width) * LOT_METRES }

    fn lot_centre(x: u8, z: u8) -> Point {
        Point::new((f32::from(x) + 0.5) * LOT_METRES, (f32::from(z) + 0.5) * LOT_METRES)
    }

    pub fn entrance(&self) -> Point {
        if let Some(site)=&self.site {return Point::new(576.,576.+site.radius()-12.);}
        let (x, z) = self.gate();
        Self::lot_centre(x, z)
    }

    pub fn surface_height(&self, at: Point) -> f32 {
        if let Some(grid)=&self.native_ground {
            let x=(at.x/8.).clamp(0.,144.); let z=(at.z/8.).clamp(0.,144.);
            let i=(x as usize).min(143); let j=(z as usize).min(143); let k=j*145+i;
            let (u,v)=(x-i as f32,z-j as f32); let (a,b,c,d)=(grid[k],grid[k+1],grid[k+145],grid[k+146]);
            return if u+v<=1. {a+(b-a)*u+(c-a)*v} else {d+(c-d)*(1.-u)+(b-d)*(1.-v)};
        }
        let x = (at.x / LOT_METRES).clamp(0., f32::from(self.settings.width));
        let z = (at.z / LOT_METRES).clamp(0., f32::from(self.settings.width));
        let i = (x as u8).min(self.settings.width - 1);
        let j = (z as u8).min(self.settings.width - 1);
        let [a, b, c, d] = self.grade(i, j).map(|height| height as f32);
        let (u, v) = (x - f32::from(i), z - f32::from(j));
        if u + v <= 1. { a + (b - a) * u + (c - a) * v }
        else { d + (c - d) * (1. - u) + (b - d) * (1. - v) }
    }

    /// Decode old saves without moving their buildings or charging for roads.
    pub fn upgrade_layout(&mut self) -> Result<(), String> {
        self.settings.validate()?;
        self.plan.verify_budget()?;
        if self.lots.is_empty() { return Ok(()); }
        let width = self.settings.width;
        if self.lots.len() != usize::from(width).pow(2)
            || !self.plan.roads.is_empty() || !self.plan.buildings.is_empty()
        {
            return Err("Invalid legacy settlement layout.".into());
        }
        let is_road = |x, z| self.lots[self.index(x, z)] == Lot::Road;
        let mut plan = Plan::default();
        for z in 0..width {
            for x in 0..width {
                let at = Self::lot_centre(x, z);
                let pose = Pose { at, heading: 0. };
                match self.lots[self.index(x, z)] {
                    Lot::Road => {
                        let east = x + 1 < width && is_road(x + 1, z);
                        let south = z + 1 < width && is_road(x, z + 1);
                        if east { plan.add_road(RoadShape::straight(at, Self::lot_centre(x + 1, z))); }
                        if south { plan.add_road(RoadShape::straight(at, Self::lot_centre(x, z + 1))); }
                        if !east && !south && (x == 0 || !is_road(x - 1, z)) && (z == 0 || !is_road(x, z - 1)) {
                            plan.add_road(RoadShape::straight(Point::new(at.x - 6., at.z), Point::new(at.x + 6., at.z)));
                        }
                    }
                    Lot::Facility(facility) => plan.add_building(pose, BuildingKind::Facility(facility), 1),
                    Lot::Zone { zone, tier } if tier <= 3 => plan.add_building(pose, BuildingKind::District(zone), tier),
                    Lot::Zone { .. } => return Err("Invalid legacy district tier.".into()),
                    Lot::Empty => (),
                }
            }
        }
        plan.verify_budget()?;
        self.plan = plan;
        self.lots.clear();
        Ok(())
    }

    pub fn building_height(&self, kind: BuildingKind, pose: Pose) -> f32 {
        kind.footprint(pose).corners().into_iter().chain([pose.at])
            .map(|p| self.surface_height(p)).fold(f32::NEG_INFINITY, f32::max)
    }

    pub fn validate_building(&self, kind: BuildingKind, pose: Pose, ignore: Option<u32>, allow_overlap: bool) -> Result<(), String> {
        self.validate_placement(kind, pose, ignore, allow_overlap, None)
    }

    pub fn validate_placement(&self, kind: BuildingKind, pose: Pose, ignore: Option<u32>, allow_overlap: bool, appearance: Option<u64>) -> Result<(), String> {
        if let Some(site) = &self.site {
            if ignore.is_none() && self.plan.buildings.len() >= MAX_BUILDINGS { return Err("Structure limit reached.".into()); }
            return self.validate_structure(site, kind, pose, ignore, appearance);
        }
        self.validate_building_in(&self.plan, kind, pose, ignore, allow_overlap, appearance.is_some())
    }

    fn validate_building_in(&self, plan: &Plan, kind: BuildingKind, pose: Pose, ignore: Option<u32>, allow_overlap: bool, free_site: bool) -> Result<(), String> {
        if ignore.is_none() && plan.buildings.len() >= MAX_BUILDINGS {
            return Err("The settlement has reached its building limit.".into());
        }
        let footprint = kind.footprint(pose);
        let corners = footprint.corners();
        if self.site.as_ref().is_some_and(|s| !corners.iter().all(|p|s.contains(*p,0.))) {return Err("Outside the city tier boundary.".into());}
        if !pose.valid() || !corners.iter().all(|p| p.inside(self.extent())) {
            return Err("Rotate or move the building inside the settlement.".into());
        }
        if !(allow_overlap && free_site) && footprint.contains(self.entrance()) {
            return Err("Keep the regional entrance clear for roads.".into());
        }
        let low = corners.into_iter().chain([pose.at]).map(|p| self.surface_height(p)).fold(f32::INFINITY, f32::min);
        if self.site.is_none() && !free_site && self.building_height(kind, pose) - low > 8. {
            return Err("The slope is too steep for this building.".into());
        }
        if !allow_overlap && !plan.building_clear(footprint, ignore) {
            return Err("Building clearance overlaps a road or structure. Move it or enable clipping.".into());
        }
        Ok(())
    }

    pub fn validate_road(&self, shape: RoadShape, ignore: Option<u32>, allow_overlap: bool) -> Result<(), String> {
        if let Some(site)=&self.site && ![shape.start,shape.control,shape.end].into_iter().all(|p|site.contains(p,plan::ROAD_HALF)){
            return Err("Road extends beyond the city boundary.".into());
        }
        if ignore.is_none() && self.plan.roads.len() >= MAX_ROADS {
            return Err("The settlement has reached its road limit.".into());
        }
        if let Some(id) = ignore
            && self.plan.frontages.values().any(|frontage| frontage.road == id)
        {
            return self.reflow_road(id, shape, allow_overlap).map(|_| ());
        }
        shape.validate(self.extent())?;
        self.plan.road_clear(shape, ignore, allow_overlap)
    }

    fn spend(&mut self, amount: i64) -> Result<(), String> {
        if amount > 0 && self.credits < amount { return Err(format!("Construction requires {amount} credits.")); }
        self.credits -= amount;
        Ok(())
    }

    pub fn build(&mut self, kind: BuildingKind, pose: Pose, allow_overlap: bool) -> Result<(), String> {
        self.build_with_appearance(kind, pose, allow_overlap, None)
    }

    pub fn build_with_appearance(&mut self, kind: BuildingKind, pose: Pose, allow_overlap: bool, appearance: Option<u64>) -> Result<(), String> {
        self.plan.verify_budget()?;
        self.validate_placement(kind, pose, None, allow_overlap, appearance)?;
        if self.site.is_none() { self.spend(kind.cost())?; }
        self.plan.add_building(pose, kind, if matches!(kind, BuildingKind::District(_)) { 0 } else { 1 });
        self.plan.buildings.last_mut().expect("new building").appearance = appearance;
        if self.site.is_none() { self.refresh(); }
        Ok(())
    }

    pub fn move_building(&mut self, id: u32, pose: Pose, allow_overlap: bool) -> Result<(), String> {
        let index = self.plan.buildings.iter().position(|b| b.id == id).ok_or("Building unavailable.")?;
        let building = self.plan.buildings[index];
        self.validate_placement(building.kind, pose, Some(id), allow_overlap, building.appearance)?;
        self.plan.buildings[index].pose = pose;
        self.plan.frontages.remove(&id);
        if self.site.is_none() { self.refresh(); }
        Ok(())
    }

    pub fn place_road(&mut self, shape: RoadShape, allow_overlap: bool) -> Result<(), String> {
        self.plan.verify_budget()?;
        self.validate_road(shape, None, allow_overlap)?;
        self.spend(shape.cost())?;
        self.plan.add_road(shape);
        self.refresh();
        Ok(())
    }

    pub fn reshape_road(&mut self, id: u32, control: Point, allow_overlap: bool) -> Result<(), String> {
        let index = self.plan.roads.iter().position(|r| r.id == id).ok_or("Road unavailable.")?;
        let old = self.plan.roads[index].shape;
        let shape = RoadShape { control, ..old };
        let revised = self.reflow_road(id, shape, allow_overlap)?;
        self.spend((shape.cost() - old.cost()).max(0))?;
        self.plan = revised;
        self.refresh();
        Ok(())
    }

    pub fn clear(&mut self, id: u32) -> Result<(), String> {
        if self.site.is_some() && id == 1 { return Err("The founding hall must remain at the charter origin.".into()); }
        if let Some(index) = self.plan.buildings.iter().position(|b| b.id == id) {
            if self.site.is_none() { self.spend(20)?; }
            self.plan.buildings.remove(index);
        } else if let Some(index) = self.plan.roads.iter().position(|r| r.id == id) {
            if self.site.is_none() { self.spend(20)?; }
            self.plan.roads.remove(index);
        } else { return Err("Construction unavailable.".into()); }
        self.plan.frontages.retain(|building, frontage| *building != id && frontage.road != id);
        if self.site.is_none() { self.refresh(); }
        Ok(())
    }

    pub fn advance(&mut self) -> Result<DayOutcome, String> {
        self.day = self.day.checked_add(1).ok_or("Settlement calendar exhausted.")?;
        let connected = self.plan.access(self.entrance());
        self.refresh_with_access(&connected);
        let census = &self.census;
        let mut capacity = census.water.min(census.power).saturating_sub(census.utility_demand);
        let mut developed = 0;
        for (building, &connected) in self.plan.buildings.iter_mut().zip(&connected) {
            let BuildingKind::District(zone) = building.kind else { continue };
            if !connected || capacity == 0 { continue; }
            let tier = &mut building.tier;
            let growth = match (zone, *tier) {
                (Zone::Residential, 0) => census.housing <= census.jobs + 30,
                (Zone::Commercial | Zone::Industrial, 0) => census.jobs <= census.housing + 24,
                (_, 1) => census.population >= 35 && census.clinics > 0 && self.day % 2 == 0,
                (_, 2) => census.population >= 90 && census.clinics > 0 && census.depots > 0
                    && self.cargo >= 2 && self.day % 3 == 0,
                _ => false,
            };
            if growth {
                if *tier == 2 { self.cargo -= 2; }
                *tier += 1;
                capacity -= 1;
                developed += 1;
            }
        }
        self.refresh_with_access(&connected);
        let target = self.census.housing.min(self.census.jobs + 15);
        self.census.population = if self.census.utility_demand > self.census.power.min(self.census.water) {
            self.census.population.saturating_sub(4)
        } else if self.census.population < target {
            target.min(self.census.population + if self.census.clinics > 0 { 10 } else { 6 } + self.census.gardens.min(3))
        } else {
            target
        };
        self.refresh_with_access(&connected);
        self.credits = (self.credits + self.census.net).clamp(-1_000_000_000, 1_000_000_000);
        let mut outcome = DayOutcome::default();
        if self.census.water.min(self.census.power) >= self.census.utility_demand {
            let mut capacity = (self.census.population / 4).min(5000u32.saturating_sub(self.cargo));
            if capacity > 0 {
                let mut factories: Vec<_> = self.plan.buildings.iter().zip(&connected)
                    .filter_map(|(building, &online)| (online && building.tier > 0
                        && building.kind == BuildingKind::District(Zone::Industrial)).then_some(building))
                    .collect();
                // Share limited labor across factories on successive days.
                let start = (self.day as usize - 1) % factories.len().max(1);
                factories.rotate_left(start);
                for building in factories {
                    if capacity == 0 { break; }
                    let produced = capacity.min(u32::from(building.tier));
                    capacity -= produced;
                    self.cargo += produced;
                    outcome.shipments.push(building.id);
                }
            }
        }
        self.bulletin = format!("Day {} · {developed} districts developed · {} net credits.", self.day, self.census.net);
        if self.settings.threat.raid_interval().is_some_and(|interval| self.day % interval == 0)
            && self.census.population > 0
        {
            self.raid += 1;
            let force = 3 + self.raid.min(24) + self.census.population / 32;
            let monster = ["womp rats", "tusk cats", "dune banthas"][(mix(self.seed ^ u64::from(self.raid)) % 3) as usize];
            if self.census.militia >= force {
                outcome.repelled_raid = true;
                self.credits = (self.credits + i64::from(force) * 30).min(1_000_000_000);
                self.bulletin = format!("Militia repelled a wave of {monster} and collected a bounty.");
            } else {
                let loss = force - self.census.militia;
                self.credits = (self.credits - i64::from(loss) * 24).max(-1_000_000_000);
                self.cargo = self.cargo.saturating_sub(loss);
                self.census.population = self.census.population.saturating_sub(loss * 2);
                self.refresh_with_access(&connected);
                self.bulletin = format!("A wave of {monster} breached the perimeter. Lost residents, credits and cargo.");
            }
        }
        Ok(outcome)
    }

    pub fn trade(&mut self, export: bool) -> Result<(), String> {
        if self.census.depots == 0 || self.census.power < self.census.utility_demand {
            return Err("Trade requires a depot connected to the regional road and sufficient power.".into());
        }
        if export {
            if self.cargo < 5 { return Err("You need 5 units of cargo to export.".into()); }
            self.cargo -= 5;
            self.credits = (self.credits + 125).min(1_000_000_000);
            self.bulletin = "Mos Eisley bought 5 units of industrial cargo for 125 credits.".into();
        } else {
            if self.credits < 180 || self.cargo > 4995 {
                return Err("Imports require 180 credits and space for 5 cargo.".into());
            }
            self.credits -= 180;
            self.cargo += 5;
            self.bulletin = "Anchorhead delivered 5 units of cargo for 180 credits.".into();
        }
        Ok(())
    }

    fn refresh(&mut self) {
        self.refresh_with_access(&self.plan.access(self.entrance()));
    }

    fn refresh_with_access(&mut self, connected: &[bool]) {
        let mut census = Census::default();
        let road_cost: i64 = self.plan.roads.iter().map(|r| r.shape.cost()).sum();
        census.net -= (road_cost + 34) / 35;
        for (building, &online) in self.plan.buildings.iter().zip(connected) {
            match building.kind {
                BuildingKind::District(zone) if online => {
                    let tier = u32::from(building.tier);
                    census.utility_demand += tier;
                    match zone {
                        Zone::Residential => census.housing += tier * 9,
                        Zone::Commercial => census.jobs += tier * 5,
                        Zone::Industrial => census.jobs += tier * 7,
                    }
                }
                BuildingKind::Facility(facility) => {
                    census.net -= if facility == Facility::Garden { 2 } else { 7 };
                    if online {
                        match facility {
                            Facility::Moisture => census.water += 16,
                            Facility::Power => census.power += 16,
                            Facility::Clinic => census.clinics += 1,
                            Facility::Militia => census.militia += 7,
                            Facility::Trade => census.depots += 1,
                            Facility::Garden => census.gardens += 1,
                        }
                    }
                }
                _ => (),
            }
        }
        census.population = self.census.population.min(census.housing);
        census.net += i64::from(census.population * 2 + census.population.min(census.jobs));
        self.census = census;
    }

}

pub fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}
