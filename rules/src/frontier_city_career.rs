//! Personal progression from committed settlement outcomes.
use super::{City, DayOutcome, Facility, Threat, Zone, plan::{Building, BuildingKind}};
use serde::{Deserialize, Serialize};

pub const HOUSING_DAYS: u8 = 3;
pub const HOUSING_RESIDENTS: u32 = 9;
pub const UTILITY_DAYS: u8 = 3;
pub const CIVIC_DAYS: u8 = 2;
pub const CIVIC_NEIGHBORHOODS: u8 = 2;
pub const CIVIC_RADIUS: f32 = 125.;
pub const DRILL_DAYS: u8 = 2;

const POWER: BuildingKind = BuildingKind::Facility(Facility::Power);
const INDUSTRY: BuildingKind = BuildingKind::District(Zone::Industrial);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Career {
    TransitTrade,
    HousingPlanning,
    UtilitiesIndustry,
    CivicServices,
    MilitiaEmergency,
}

impl Career {
    pub const ALL: [Self; 5] = [
        Self::TransitTrade, Self::HousingPlanning, Self::UtilitiesIndustry,
        Self::CivicServices, Self::MilitiaEmergency,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::TransitTrade => "Transit & Trade",
            Self::HousingPlanning => "Housing & Planning",
            Self::UtilitiesIndustry => "Utilities & Industry",
            Self::CivicServices => "Civic Services",
            Self::MilitiaEmergency => "Militia & Emergency Services",
        }
    }

    pub fn assignment(self) -> &'static str {
        match self {
            Self::TransitTrade => "Open the Trade Route",
            Self::HousingPlanning => "Found the First Neighborhood",
            Self::UtilitiesIndustry => "Power the Frontier",
            Self::CivicServices => "A Clinic Within Reach",
            Self::MilitiaEmergency => "Hold the Perimeter",
        }
    }

    fn site_kind(self) -> BuildingKind {
        match self {
            Self::TransitTrade => BuildingKind::Facility(Facility::Trade),
            Self::HousingPlanning => BuildingKind::District(Zone::Residential),
            Self::UtilitiesIndustry => BuildingKind::Facility(Facility::Moisture),
            Self::CivicServices => BuildingKind::Facility(Facility::Clinic),
            Self::MilitiaEmergency => BuildingKind::Facility(Facility::Militia),
        }
    }
}

/// Award flags also serve as permanent receipts. A project can lose service,
/// and a completed award survives later edits and reconnects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub career: Career,
    pub site: Option<u32>,
    pub commissioned: bool,
    pub anchorhead_import: bool,
    pub housing_days: u8,
    pub complete: bool,
    pub charter: bool,
    last_housing_day: Option<u32>,
    #[serde(default)]
    pub details: Details,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub power_project: Option<u32>,
    pub factory: Option<u32>,
    pub shipment: bool,
    pub service_days: u8,
    pub neighborhoods: u8,
    last_service_day: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    Edit,
    Build(u32, BuildingKind),
    Advance(&'a DayOutcome),
    Import,
    Export,
}

fn online_project(city: &City, access: &[bool], site: Option<u32>, kind: BuildingKind) -> Option<Building> {
    city.plan.buildings.iter().zip(access).find_map(|(&building, &online)| {
        (Some(building.id) == site && online && building.kind == kind && building.tier > 0).then_some(building)
    })
}

fn track_project(site: &mut Option<u32>, kind: BuildingKind, city: &City, access: &[bool], event: Event<'_>) -> bool {
    let previous = *site;
    if let Event::Build(id, built_kind) = event
        && built_kind == kind && online_project(city, access, *site, kind).is_none()
    {
        *site = Some(id);
    }
    if site.is_some_and(|id| !city.plan.buildings.iter().any(|building| building.id == id)) {
        *site = None;
    }
    *site != previous
}

fn streak(days: &mut u8, last_day: &mut Option<u32>, day: u32, ready: bool, event: Event<'_>) {
    if !ready {
        *days = 0;
        *last_day = None;
    } else if matches!(event, Event::Advance(_)) && *last_day != Some(day) {
        if *last_day != day.checked_sub(1) { *days = 0; }
        *days = days.saturating_add(1);
        *last_day = Some(day);
    }
}

fn neighborhoods(city: &City, access: &[bool], clinic: Option<Building>) -> u8 {
    let Some(clinic) = clinic else { return 0 };
    city.plan.buildings.iter().zip(access).filter(|(building, online)| {
        **online && building.kind == BuildingKind::District(Zone::Residential) && building.tier > 0
            && building.pose.at.vector().distance_squared(clinic.pose.at.vector()) <= CIVIC_RADIUS.powi(2)
    }).take(usize::from(CIVIC_NEIGHBORHOODS)).count() as u8
}

impl Progress {
    pub fn new(career: Career) -> Self {
        Self {
            career, site: None, commissioned: false, anchorhead_import: false,
            housing_days: 0, complete: false, charter: false, last_housing_day: None,
            details: Details::default(),
        }
    }

    pub fn xp(&self) -> u32 {
        u32::from(self.commissioned) * 25 + u32::from(self.complete) * 75 + u32::from(self.charter) * 50
    }

    fn housing_ready(city: &City) -> bool {
        city.census.population >= HOUSING_RESIDENTS
            && city.census.water.min(city.census.power) >= city.census.utility_demand
    }

    fn utility_ready(&self, city: &City, access: &[bool], primary: Option<Building>) -> bool {
        primary.is_some() && online_project(city, access, self.details.power_project, POWER).is_some()
            && city.census.water.min(city.census.power) > city.census.utility_demand
    }

    /// Trade and construction events are supplied for their actor only.
    /// Every active builder observes a committed day advance.
    pub fn observe(&mut self, city: &City, access: &[bool], event: Event<'_>) {
        let kind = self.career.site_kind();
        let changed_site = track_project(&mut self.site, kind, city, access, event);
        let changed_power = if self.career == Career::UtilitiesIndustry {
            track_project(&mut self.details.factory, INDUSTRY, city, access, event);
            track_project(&mut self.details.power_project, POWER, city, access, event)
        } else { false };
        if !self.complete && (changed_site || changed_power) {
            self.anchorhead_import = false;
            self.housing_days = 0;
            self.last_housing_day = None;
            self.details.service_days = 0;
            self.details.last_service_day = None;
        }
        if self.complete { return; }
        let primary = online_project(city, access, self.site, kind);
        match self.career {
            Career::TransitTrade => {
                if primary.is_none() || city.census.power == 0 || city.census.power < city.census.utility_demand { return; }
                self.commissioned = true;
                if matches!(event, Event::Import) { self.anchorhead_import = true; }
                if matches!(event, Event::Export) && self.anchorhead_import { self.complete = true; }
            }
            Career::HousingPlanning => {
                self.commissioned |= primary.is_some();
                streak(&mut self.housing_days, &mut self.last_housing_day, city.day,
                    primary.is_some() && Self::housing_ready(city), event);
                self.complete = self.housing_days >= HOUSING_DAYS;
            }
            Career::UtilitiesIndustry => {
                let ready = self.utility_ready(city, access, primary);
                self.commissioned |= ready;
                if let Event::Advance(outcome) = event
                    && self.details.factory.is_some_and(|id| outcome.shipments.contains(&id))
                {
                    self.details.shipment = true;
                }
                self.complete = self.service_streak(city, ready, event, UTILITY_DAYS) && self.details.shipment;
            }
            Career::CivicServices => {
                self.commissioned |= primary.is_some();
                self.details.neighborhoods = neighborhoods(city, access, primary);
                let ready = self.details.neighborhoods >= CIVIC_NEIGHBORHOODS && Self::housing_ready(city);
                self.complete = self.service_streak(city, ready, event, CIVIC_DAYS);
            }
            Career::MilitiaEmergency => {
                let ready = primary.is_some() && city.census.population > 0;
                self.commissioned |= ready;
                if city.settings.threat == Threat::Peaceful {
                    self.complete = self.service_streak(city, ready, event, DRILL_DAYS);
                } else if ready && matches!(event, Event::Advance(outcome) if outcome.repelled_raid) {
                    self.complete = true;
                }
            }
        }
    }

    fn service_streak(&mut self, city: &City, ready: bool, event: Event<'_>, target: u8) -> bool {
        streak(&mut self.details.service_days, &mut self.details.last_service_day, city.day, ready, event);
        self.details.service_days = self.details.service_days.min(target);
        self.details.service_days >= target
    }

    pub fn qualifies_for_team_charter(&self, city: &City, access: &[bool]) -> bool {
        if !self.complete || !Self::housing_ready(city) { return false; }
        let primary = online_project(city, access, self.site, self.career.site_kind());
        match self.career {
            Career::UtilitiesIndustry => self.utility_ready(city, access, primary),
            Career::CivicServices => neighborhoods(city, access, primary) >= CIVIC_NEIGHBORHOODS,
            _ => primary.is_some(),
        }
    }
}
