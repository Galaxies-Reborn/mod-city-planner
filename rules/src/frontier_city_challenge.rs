//! Shared solo challenge rules. Only the authority creates runs and records results.
use super::{Action, City, DayOutcome, Settings, Threat};
use serde::{Deserialize, Serialize};

pub const SEASON: u16 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    #[default]
    Bronze,
    Silver,
    Gold,
}

pub struct Rules {
    pub name: &'static str,
    pub days: u32,
    pub residents: u32,
    pub funds: i64,
    pub seed: u64,
    pub threat: Threat,
}

impl Tier {
    pub const ALL: [Self; 3] = [Self::Bronze, Self::Silver, Self::Gold];

    pub const fn code(self) -> u8 {
        match self { Self::Bronze => 1, Self::Silver => 2, Self::Gold => 3 }
    }

    pub fn from_code(code: u8) -> Result<Self, String> {
        Self::ALL.into_iter().find(|tier| tier.code() == code).ok_or_else(|| "Unknown challenge tier.".into())
    }

    pub const fn rules(self) -> Rules {
        match self {
            Self::Bronze => Rules { name: "Bronze · Mos Delta", days: 18, residents: 36,
                funds: 7000, seed: 0xbb7f23, threat: Threat::Peaceful },
            Self::Silver => Rules { name: "Silver · Anchorhead Basin", days: 24, residents: 63,
                funds: 6700, seed: 0xa09581, threat: Threat::Standard },
            Self::Gold => Rules { name: "Gold · Dune Sea Crossing", days: 30, residents: 90,
                funds: 6400, seed: 0x8de84a, threat: Threat::Hostile },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub season: u16,
    pub tier: Tier,
    pub shipments: u32,
    pub defenses: u32,
    pub breaches: u32,
    pub result: Option<Score>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    pub points: u32,
    pub residents: u32,
    pub qualified: bool,
}

impl Run {
    pub fn start(tier: Tier) -> Result<City, String> {
        let rules = tier.rules();
        let settings = Settings { name: rules.name.into(), seed: format!("{:x}", rules.seed), width: 24, threat: rules.threat };
        let mut city = City::new(settings, rules.seed)?;
        city.credits = rules.funds;
        city.challenge = Some(Self { season: SEASON, tier, shipments: 0, defenses: 0, breaches: 0, result: None });
        Ok(city)
    }

    pub fn score(&self, city: &City) -> Score {
        let census = &city.census;
        let jobs_filled = census.jobs.min(census.population);
        let points = (u64::from(census.population) * 100 + u64::from(jobs_filled) * 35
            + u64::from(self.shipments) * 30 + u64::from(self.defenses) * 240)
            .saturating_sub(u64::from(self.breaches) * 320).min(u64::from(u32::MAX)) as u32;
        let qualified = census.population >= self.tier.rules().residents
            && city.credits >= 0 && census.water.min(census.power) >= census.utility_demand;
        Score { points, residents: census.population, qualified }
    }

    pub fn allow(&self, action: &Action) -> Result<(), String> {
        if self.result.is_some() { return Err("Challenge complete. Start a new attempt from Challenges.".into()); }
        if self.season != SEASON { return Err("This challenge season has ended.".into()); }
        match action {
            Action::Invite { .. } | Action::Revoke { .. } | Action::ChooseCareer { .. } =>
                Err("Challenges are solo settlements.".into()),
            Action::Build { allow_overlap: true, .. } | Action::MoveBuilding { allow_overlap: true, .. }
            | Action::Road { allow_overlap: true, .. } | Action::ReshapeRoad { allow_overlap: true, .. }
            | Action::ZoneCircle { allow_overlap: true, .. } => Err("Challenge construction requires clearances.".into()),
            _ => Ok(()),
        }
    }

    pub fn record_day(city: &mut City, prior_raid: u32, outcome: &DayOutcome) -> Option<Score> {
        let mut run = city.challenge.take()?;
        run.shipments += outcome.shipments.len() as u32;
        if outcome.repelled_raid { run.defenses += 1; }
        else if city.raid > prior_raid { run.breaches += 1; }
        if city.day >= run.tier.rules().days { run.result = Some(run.score(city)); }
        let result = run.result;
        city.challenge = Some(run);
        result
    }
}
