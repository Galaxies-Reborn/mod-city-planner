//! Bounded, persistent landscape edits in municipal metres.
use super::{City, LOT_METRES, plan::Point};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LandscapeTool {
    Palm,
    Shrub,
    Uproot,
    Raise,
    Lower,
}

impl LandscapeTool {
    pub const ALL: [Self; 5] = [
        Self::Palm,
        Self::Shrub,
        Self::Uproot,
        Self::Raise,
        Self::Lower,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Palm => "Plant palm",
            Self::Shrub => "Plant shrub",
            Self::Uproot => "Uproot",
            Self::Raise => "Raise ground",
            Self::Lower => "Lower ground",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Self::Palm | Self::Shrub => "Plant on open ground for 10 credits.",
            Self::Uproot => "Select a planting to remove it.",
            Self::Raise | Self::Lower => "Grade the nearest terrain vertex by 2 m for 25 credits.",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Landscape {
    #[serde(default)]
    pub plants: BTreeMap<u32, LandscapeTool>,
    #[serde(default)]
    heights: BTreeMap<u16, i16>,
    #[serde(default)]
    pub grade_revision: u32,
}
impl Landscape {
    pub fn delta(&self, x: u8, z: u8) -> i32 {
        i32::from(*self.heights.get(&u16::from_be_bytes([x, z])).unwrap_or(&0))
    }
    pub fn position(key: u32) -> Point {
        Point::new((key >> 16) as f32 * 2., (key & 65535) as f32 * 2.)
    }
}
impl City {
    pub fn landscape_edit(&mut self, tool: LandscapeTool, at: Point) -> Result<(), String> {
        if !at.inside(self.extent()) {
            return Err("Select ground inside the city.".into());
        }
        let key = (((at.x / 2.).round() as u32) << 16) | (at.z / 2.).round() as u32;
        match tool {
            LandscapeTool::Palm | LandscapeTool::Shrub => {
                let centre = Landscape::position(key);
                if self.landscape.plants.len() >= 512
                    || self.landscape.plants.contains_key(&key)
                    || self.plan.building_at(centre).is_some()
                    || self.plan.road_at(centre).is_some()
                {
                    return Err("Choose an empty planting site within the 512-plant limit.".into());
                }
                self.spend(10)?;
                self.landscape.plants.insert(key, tool);
            }
            LandscapeTool::Uproot => {
                let nearest = self
                    .landscape
                    .plants
                    .keys()
                    .copied()
                    .map(|k| {
                        (
                            k,
                            Landscape::position(k)
                                .vector()
                                .distance_squared(at.vector()),
                        )
                    })
                    .filter(|(_, d)| *d <= 36.)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .ok_or("Select a planting within 6 m.")?
                    .0;
                self.landscape.plants.remove(&nearest);
            }
            LandscapeTool::Raise | LandscapeTool::Lower => {
                let x = (at.x / LOT_METRES).round() as u8;
                let z = (at.z / LOT_METRES).round() as u8;
                let step = if tool == LandscapeTool::Raise { 2 } else { -2 };
                if !(0..=70).contains(&(self.height(x, z) + step)) {
                    return Err("Terrain height limit reached.".into());
                }
                let delta = (self.landscape.delta(x, z) + step) as i16;
                self.spend(25)?;
                let key = u16::from_be_bytes([x, z]);
                if delta == 0 {
                    self.landscape.heights.remove(&key);
                } else {
                    self.landscape.heights.insert(key, delta);
                }
                self.landscape.grade_revision += 1;
            }
        }
        self.bulletin = format!("{} complete.", tool.name());
        Ok(())
    }
}
