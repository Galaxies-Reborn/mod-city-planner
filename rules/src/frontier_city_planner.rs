use super::{
    City, Facility, Settings,
    plan::{BuildingKind, Plan, Point, Pose},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub struct Structure {
    pub id: u64, pub path: &'static str, pub planets: &'static str, pub rank: u8,
    pub mayor: bool, pub ability: &'static str, pub unique: bool, pub width: u8, pub length: u8, pub lots: u8,
}
pub static STRUCTURES: &[Structure] = include!("structure_inventory.rs");

pub fn structure(id: u64) -> Option<&'static Structure> {
    STRUCTURES.binary_search_by_key(&id, |s| s.id).ok().map(|i| &STRUCTURES[i])
}
impl Structure {
    pub fn available(&self, site: &Site) -> bool {
        self.planets.split('|').any(|p| p == site.planet) && self.rank <= site.tier && !self.path.contains("/shared_cityhall_")
    }
    pub fn decoration(&self) -> bool { self.path.starts_with("object/tangible/furniture/city/") }
    pub fn footprint(&self, pose: Pose) -> super::plan::Footprint {
        let size = if self.width > 0 && self.length > 0 { [self.width as f32 * 8., self.length as f32 * 8.] }
            else if self.decoration() { [2., 2.] } else if self.path.contains("cityhall") { [72., 56.] } else { [32., 32.] };
        BuildingKind::sized_footprint(pose, size)
    }
}
pub const STRUCTURE_KIND: BuildingKind = BuildingKind::Facility(Facility::Garden);
pub const PLANETS: [&str; 3] = ["tatooine", "naboo", "corellia"];
pub const TIERS: [(&str, f32); 5] = [
    ("Outpost", 150.),
    ("Village", 200.),
    ("Township", 300.),
    ("City", 400.),
    ("Metropolis", 450.),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub planet: String,
    /// SWG world coordinates, metres east and north.
    pub east: i32,
    pub north: i32,
    pub tier: u8,
    pub terrain_sha256: String,
    pub environment_family: u16,
    #[serde(default)]
    pub region: Option<String>,
}
impl Site {
    pub fn radius(&self) -> f32 {
        TIERS
            .get(self.tier.wrapping_sub(1) as usize)
            .map_or(0., |t| t.1)
    }
    pub fn hall(&self) -> String {
        format!(
            "object/building/player/city/shared_cityhall_{}.iff",
            self.planet
        )
    }
    pub fn validate(&self) -> Result<(), String> {
        if self
            .region
            .as_ref()
            .is_some_and(|r| r.len() > 160 || r.chars().any(char::is_control))
            || !PLANETS.contains(&self.planet.as_str())
            || self.radius() == 0.
            || self.east.unsigned_abs() > 7616
            || self.north.unsigned_abs() > 7616
            || self.terrain_sha256.len() != 64
            || !self.terrain_sha256.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err("Invalid planet, tier, terrain revision or world coordinates.".into());
        }
        let hall = structure(self.hall_id()).ok_or("City hall unavailable.")?;
        self.check_land(hall.footprint(Pose { at: Self::local_centre(), heading: 0. }))
    }
    fn check_land(&self, footprint: super::plan::Footprint) -> Result<(), String> {
        // Structures use quarter turns, so the world-space bounds are axis-aligned.
        let corners = footprint.corners().map(|p| self.world(p));
        let bounds = |axis:usize| corners.iter().map(|p|p[axis]).fold((f32::INFINITY,f32::NEG_INFINITY), |(lo,hi),v|(lo.min(v),hi.max(v)));
        let (left,right) = bounds(0); let (bottom,top) = bounds(1);
        const REGIONS: &[(&str,&str,f32,f32,f32,f32,bool)] = include!("no_build_regions.rs");
        for &(planet,name,x,z,a,b,circle) in REGIONS {
            if planet != self.planet { continue; }
            let blocked = if circle { (x-x.clamp(left,right)).hypot(z-z.clamp(bottom,top)) <= a }
                else { left <= x.max(a) && right >= x.min(a) && bottom <= z.max(b) && top >= z.min(b) };
            if blocked { return Err(format!("Protected land: {}", name.replace('_', " "))); }
        }
        Ok(())
    }
    pub fn local_centre() -> Point {
        Point::new(576., 576.)
    }
    pub fn contains(&self, at: Point, margin: f32) -> bool {
        at.vector().distance(Self::local_centre().vector()) <= self.radius() - margin
    }
    pub fn world(&self, at: Point) -> [f32; 2] {
        [
            self.east as f32 + 576. - at.x,
            self.north as f32 + at.z - 576.,
        ]
    }
    fn hall_id(&self) -> u64 {
        self.hall().bytes().fold(0xcbf29ce484222325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Charter {
    pub version: u8,
    pub site: Site,
    pub name: String,
    pub plan: Plan,
}
impl Charter {
    pub fn found(site: Site, name: String) -> Result<Self, String> {
        site.validate()?;
        let mut plan = Plan::default();
        plan.add_building(
            Pose {
                at: Site::local_centre(),
                heading: 0.,
            },
            BuildingKind::Facility(Facility::Trade),
            1,
        );
        plan.buildings[0].appearance = Some(site.hall_id());
        Ok(Self {
            version: 1,
            site,
            name,
            plan,
        })
    }
    pub fn city(self) -> Result<City, String> {
        if self.version != 1 {
            return Err("Unsupported charter version.".into());
        }
        self.site.validate()?;
        let mut city = City::new(
            Settings {
                name: self.name,
                width: 24,
                ..Settings::default()
            },
            1,
        )?;
        city.plan = self.plan;
        city.site = Some(self.site);
        city.validate_charter()?;
        Ok(city)
    }
}
impl City {
    pub fn charter(&self) -> Option<Charter> {
        Some(Charter {
            version: 1,
            site: self.site.clone()?,
            name: self.settings.name.clone(),
            plan: self.plan.clone(),
        })
    }
    pub fn structure_footprint(&self, kind: BuildingKind, pose: Pose, appearance: Option<u64>) -> super::plan::Footprint {
        self.site.as_ref().and(appearance).and_then(structure).map_or_else(|| kind.footprint(pose), |s| s.footprint(pose))
    }
    pub fn structure_at(&self, point: Point) -> Option<super::plan::Building> {
        self.plan.buildings.iter().rev().find(|b| self.structure_footprint(b.kind,b.pose,b.appearance).contains(point)).copied()
    }
    pub fn validate_structure(&self, site: &Site, kind: BuildingKind, pose: Pose, ignore: Option<u32>, appearance: Option<u64>) -> Result<(), String> {
        let s = appearance.and_then(structure).ok_or("Select a player structure from the deed catalog.")?;
        if ignore == Some(1) || kind != STRUCTURE_KIND || !s.available(site) {
            return Err("This structure is unavailable for this planet or city rank.".into());
        }
        let footprint = s.footprint(pose);
        if !pose.valid() || !footprint.corners().into_iter().all(|p| site.contains(p, 0.)) {
            return Err("The entire structure must fit inside the charter boundary.".into());
        }
        if !s.decoration() && pose.heading % 90. != 0. { return Err("Deeded structures rotate in quarter turns.".into()); }
        site.check_land(footprint)?;
        if s.decoration() && self.plan.buildings.iter().filter(|b| Some(b.id) != ignore && b.appearance.and_then(structure).is_some_and(Structure::decoration)).count() >= usize::from(site.tier)*10 {
            return Err("This city has reached its rank's outdoor decoration limit.".into());
        }
        for b in self.plan.buildings.iter().filter(|b| Some(b.id) != ignore) {
            if s.unique && b.appearance == appearance { return Err("This city already has that municipal structure.".into()); }
            let other = b.appearance.and_then(structure).map_or_else(|| b.kind.footprint(b.pose), |rule| rule.footprint(b.pose));
            if footprint.overlaps(other) { return Err("The structure footprints overlap.".into()); }
        }
        Ok(())
    }
    pub fn validate_charter(&self) -> Result<(), String> {
        let Some(site) = &self.site else {
            return Ok(());
        };
        self.plan.verify_budget()?;
        if !self.plan.roads.is_empty() || !self.plan.frontages.is_empty() { return Err("Simulation roads and zones cannot be imported into a player city.".into()); }
        let mut ids = BTreeSet::new();
        for b in &self.plan.buildings {
            if b.id != 1 { self.validate_structure(site, b.kind, b.pose, Some(b.id), b.appearance)?; }
            if b.id == 0
                || !ids.insert(b.id)
                || !b.pose.valid()
                || b.tier != 1
            {
                return Err("Building extends beyond the charter or has an invalid record.".into());
            }
        }
        if !self.plan.buildings.iter().any(|b| {
            b.id == 1
                && b.pose.at == Site::local_centre()
                && b.pose.heading == 0.
                && b.kind == BuildingKind::Facility(Facility::Trade)
                && b.appearance == Some(site.hall_id())
        }) {
            return Err("The founding city hall must remain at the charter origin.".into());
        }
        if !self.plan.ids_follow(&ids) {
            return Err("Invalid city object references.".into());
        }
        Ok(())
    }
}
