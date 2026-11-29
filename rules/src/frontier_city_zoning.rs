//! Roadside zoning uses continuous road geometry and stable frontage anchors.
use super::{City, Zone, plan::{BuildingKind, MAX_BUILDINGS, Plan, Point, Pose, ROAD_HALF, Road, RoadShape}};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MIN_RADIUS: f32 = 24.;
pub const MAX_RADIUS: f32 = 132.;
const LOT_SPACING: f32 = 40.;
const MAX_PER_STROKE: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Frontage {
    pub road: u32,
    pub slot: u8,
    pub opposite: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ZonedSite {
    pub frontage: Frontage,
    pub pose: Pose,
}

fn slots(road: Road) -> u8 {
    // The count stays fixed while the road is bent, because its ends stay put.
    (road.shape.start.vector().distance(road.shape.end.vector()) / LOT_SPACING)
        .floor().max(1.) as u8
}

fn pose(road: Road, frontage: Frontage, kind: BuildingKind, extra_setback: f32, along_slot: f32) -> Pose {
    let samples = road.shape.samples();
    let segments = samples.windows(2).map(|pair| {
        let a = pair[0].vector();
        let b = pair[1].vector();
        (a, b - a, a.distance(b))
    });
    let length: f32 = segments.clone().map(|(_, _, length)| length).sum();
    let mut remaining = length * (f32::from(frontage.slot) + along_slot) / f32::from(slots(road));
    for (start, delta, distance) in segments {
        if remaining <= distance && distance > 0. {
            let tangent = delta / distance;
            let sign = if frontage.opposite { -1. } else { 1. };
            let setback = ROAD_HALF + kind.dimensions()[1] / 2. + 3. + extra_setback;
            let centre = start + tangent * remaining + tangent.perp() * sign * setback;
            let heading = tangent.y.atan2(tangent.x).to_degrees() + if frontage.opposite { 180. } else { 0. };
            return Pose { at: centre.into(), heading: heading.rem_euclid(360.) };
        }
        remaining -= distance;
    }
    Pose { at: road.shape.end, heading: 0. }
}

fn clear_pose(city: &City, plan: &Plan, road: Road, frontage: Frontage, kind: BuildingKind, clipping: bool,
    stations: &[f32], accepts: impl Fn(Pose) -> bool,
) -> Option<Pose> {
    // Derive a stable address within the frontage, so repeated strokes and reflow
    // agree while adjacent plots can vary independently on either side of a road.
    let seed = super::mix(city.seed ^ (u64::from(road.id) << 16)
        ^ (u64::from(frontage.slot) << 1) ^ u64::from(frontage.opposite));
    let jitter = ((seed & 255) as f32 / 255. - 0.5) * 0.26;
    let yard = ((seed >> 8 & 255) as f32 / 255.) * 5.;
    stations.iter().flat_map(|&station| [(station + jitter, yard), (station, 0.), (station, 3.), (station, 6.), (station, 9.)])
        .find_map(|(station, setback)| {
        let candidate = pose(road, frontage, kind, setback, station);
        (accepts(candidate) && city.validate_building_in(plan, kind, candidate, None, clipping, false).is_ok()).then_some(candidate)
    })
}

impl City {
    pub fn preview_zone(&self, zone: Zone, centre: Point, radius: f32, clipping: bool) -> Result<Vec<ZonedSite>, String> {
        if !centre.inside(self.extent()) || !(MIN_RADIUS..=MAX_RADIUS).contains(&radius) {
            return Err("Place the zoning brush inside the city and use a supported radius.".into());
        }
        let kind = BuildingKind::District(zone);
        let limit = MAX_BUILDINGS.saturating_sub(self.plan.buildings.len())
            .min((self.credits.max(0) / kind.cost()) as usize)
            .min(MAX_PER_STROKE);
        if limit == 0 {
            return Err("Zoning needs construction capacity and 80 credits per district.".into());
        }
        let mut candidates = Vec::new();
        let occupied: BTreeSet<_> = self.plan.frontages.values().copied().collect();
        let centre = centre.vector();
        for &road in &self.plan.roads {
            if road.shape.start.vector().distance(centre) > radius + 430.
                || !road.shape.near(centre, radius + ROAD_HALF + kind.dimensions()[1] / 2. + 13.) { continue; }
            for slot in 0..slots(road) {
                for opposite in [false, true] {
                    let frontage = Frontage { road: road.id, slot, opposite };
                    if occupied.contains(&frontage) { continue; }
                    let estimate = pose(road, frontage, kind, 0., 0.5).at.vector().distance(centre);
                    if estimate <= radius + 16. {
                        candidates.push((estimate, road, frontage));
                    }
                }
            }
        }
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut sites: Vec<ZonedSite> = Vec::new();
        for (_, road, frontage) in candidates {
            if sites.len() == limit { break; }
            let accepts = |pose: Pose| pose.at.vector().distance(centre) <= radius
                && (clipping || sites.iter().all(|site| !kind.footprint(pose).overlaps(kind.footprint(site.pose))));
            let Some(pose) = clear_pose(self, &self.plan, road, frontage, kind, clipping,
                &[0.5, 0.4, 0.6], accepts) else { continue };
            sites.push(ZonedSite { frontage, pose });
        }
        if sites.is_empty() {
            return Err("Paint beside a road with room for new districts.".into());
        }
        Ok(sites)
    }

    pub fn zone_circle(&mut self, zone: Zone, centre: Point, radius: f32, clipping: bool) -> Result<u32, String> {
        self.plan.verify_budget()?;
        let sites = self.preview_zone(zone, centre, radius, clipping)?;
        let kind = BuildingKind::District(zone);
        let count = sites.len();
        self.spend(kind.cost() * count as i64)?;
        let start = self.plan.buildings.len();
        for site in sites {
            self.plan.add_building(site.pose, kind, 0);
            let id = self.plan.buildings.last().expect("new district receipt").id;
            self.plan.frontages.insert(id, site.frontage);
        }
        let id = self.plan.buildings[start].id;
        self.refresh();
        self.bulletin = format!("Zoned {count} road-facing districts.");
        Ok(id)
    }

    pub(super) fn reflow_road(&self, id: u32, shape: RoadShape, clipping: bool) -> Result<Plan, String> {
        shape.validate(self.extent())?;
        let mut plan = self.plan.clone();
        let attached = |id_to_check| self.plan.frontages.get(&id_to_check).filter(|anchor| anchor.road == id).copied();
        plan.buildings.retain(|building| attached(building.id).is_none());
        plan.road_clear(shape, Some(id), clipping)?;
        let road = plan.roads.iter_mut().find(|road| road.id == id).ok_or("Road unavailable.")?;
        road.shape = shape;
        let road = *road;
        let mut frontage_order: Vec<_> = self.plan.buildings.iter().copied()
            .filter_map(|building| attached(building.id).map(|anchor| (anchor, building))).collect();
        frontage_order.sort_by_key(|(anchor, _)| (anchor.opposite, anchor.slot));
        for (frontage, mut building) in frontage_order {
            // Closely packed lots can slide inside their stations. Trying
            // the earlier station positions first leaves room for the next lot.
            let Some(pose) = clear_pose(self, &plan, road, frontage, building.kind, clipping,
                &[0.5, 0.4, 0.3, 0.6, 0.7, 0.22, 0.78], |_| true) else {
                return Err("The bend leaves too little clearance for its roadside districts.".into());
            };
            building.pose = pose;
            plan.buildings.push(building);
        }
        plan.buildings.sort_by_key(|building| building.id);
        Ok(plan)
    }
}
