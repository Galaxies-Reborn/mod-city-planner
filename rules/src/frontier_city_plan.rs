//! Continuous placement geometry and the persistent city plan.
use super::{Facility, Zone};
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

pub const ROAD_HALF: f32 = 5.75;
pub const ROAD_SNAP: f32 = 9.;
pub const MAX_ROADS: usize = 512;
pub const MAX_BUILDINGS: usize = 1024;
const CONNECTION_GAP: f32 = 0.35;
const FRONTAGE: f32 = 43.;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: f32,
    pub z: f32,
}

impl Point {
    pub const fn new(x: f32, z: f32) -> Self { Self { x, z } }
    pub fn vector(self) -> Vec2 { Vec2::new(self.x, self.z) }
    pub fn inside(self, extent: f32) -> bool {
        (0. ..=extent).contains(&self.x) && (0. ..=extent).contains(&self.z)
    }
}

impl From<Vec2> for Point {
    fn from(v: Vec2) -> Self { Self::new(v.x, v.y) }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub at: Point,
    /// Clockwise seen from above, in degrees.
    pub heading: f32,
}

impl Pose {
    pub fn valid(self) -> bool { (0. ..360.).contains(&self.heading) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildingKind {
    District(Zone),
    Facility(Facility),
}

impl BuildingKind {
    pub const fn cost(self) -> i64 {
        match self { Self::District(_) => 80, Self::Facility(facility) => facility.cost() }
    }

    /// Conservative rotated construction envelopes in metres. Districts
    /// reserve room for their largest stage, so upgrades keep clearances.
    pub const fn dimensions(self) -> [f32; 2] {
        match self {
            Self::District(Zone::Residential) => [30., 27.],
            Self::District(Zone::Commercial) => [36., 30.],
            Self::District(Zone::Industrial) => [35., 32.],
            Self::Facility(Facility::Moisture) => [14., 15.],
            Self::Facility(Facility::Power) => [28., 19.],
            Self::Facility(Facility::Clinic) => [34., 28.],
            Self::Facility(Facility::Militia) => [22., 23.],
            Self::Facility(Facility::Trade) => [38., 34.],
            Self::Facility(Facility::Garden) => [24., 24.],
        }
    }

    pub fn footprint(self, pose: Pose) -> Footprint {
        Self::sized_footprint(pose, self.dimensions())
    }

    pub fn sized_footprint(pose: Pose, dimensions: [f32; 2]) -> Footprint {
        let (sin, cos) = pose.heading.to_radians().sin_cos();
        Footprint {
            centre: pose.at.vector(), axes: [Vec2::new(cos, sin), Vec2::new(-sin, cos)],
            half: Vec2::from_array(dimensions) / 2.,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Footprint {
    centre: Vec2,
    axes: [Vec2; 2],
    half: Vec2,
}

impl Footprint {
    pub fn corners(self) -> [Point; 4] {
        let x = self.axes[0] * self.half.x;
        let z = self.axes[1] * self.half.y;
        [self.centre - x - z, self.centre + x - z, self.centre + x + z, self.centre - x + z].map(Point::from)
    }

    pub fn contains(self, point: Point) -> bool {
        let delta = point.vector() - self.centre;
        delta.dot(self.axes[0]).abs() <= self.half.x && delta.dot(self.axes[1]).abs() <= self.half.y
    }

    pub fn overlaps(self, other: Self) -> bool {
        let delta = other.centre - self.centre;
        if delta.length_squared() >= (self.half.length() + other.half.length()).powi(2) { return false; }
        let radius = |shape: Self, axis: Vec2| {
            shape.axes[0].dot(axis).abs() * shape.half.x + shape.axes[1].dot(axis).abs() * shape.half.y
        };
        self.axes.into_iter().chain(other.axes).all(|axis| {
            delta.dot(axis).abs() < radius(self, axis) + radius(other, axis) - 0.01
        })
    }

    fn distance_to_segment(self, a: Vec2, b: Vec2) -> f32 {
        if self.contains(a.into()) || self.contains(b.into()) { return 0.; }
        let v = self.corners().map(Point::vector);
        (0..4).map(|i| segment_gap(a, b, v[i], v[(i + 1) % 4]))
            .fold(f32::INFINITY, f32::min)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadShape {
    pub start: Point,
    pub control: Point,
    pub end: Point,
}

impl RoadShape {
    pub fn straight(start: Point, end: Point) -> Self {
        Self { start, control: ((start.vector() + end.vector()) / 2.).into(), end }
    }

    // A quadratic stays inside its control hull. Reject distant queries before tessellating.
    fn bounds(self) -> (Vec2, Vec2) {
        let (a,b,c) = (self.start.vector(), self.control.vector(), self.end.vector());
        (a.min(b).min(c), a.max(b).max(c))
    }

    pub(super) fn near(self, p: Vec2, reach: f32) -> bool {
        let (lo,hi) = self.bounds();
        p.cmpge(lo - Vec2::splat(reach)).all() && p.cmple(hi + Vec2::splat(reach)).all()
    }

    pub fn samples(self) -> Vec<Point> {
        let a = self.start.vector();
        let b = self.control.vector();
        let c = self.end.vector();
        let steps = (((b - a).length() + (c - b).length()) / 6.).ceil().clamp(2., 64.) as u32;
        (0..=steps).map(|i| {
            let t = i as f32 / steps as f32;
            a.lerp(b, t).lerp(b.lerp(c, t), t).into()
        }).collect()
    }

    pub fn cost(self) -> i64 {
        let path = self.samples();
        let length: f32 = path.windows(2).map(|p| p[0].vector().distance(p[1].vector())).sum();
        (length * (35. / 48.)).ceil() as i64
    }

    pub fn validate(self, extent: f32) -> Result<(), String> {
        if ![self.start, self.control, self.end].into_iter().all(|p| p.inside(extent)) {
            return Err("The road must stay inside the settlement.".into());
        }
        let a = self.start.vector();
        let b = self.control.vector();
        let c = self.end.vector();
        let chord = c - a;
        let length = chord.length();
        let progress = (b - a).dot(chord);
        if !(9. ..=320.).contains(&length) || (b - a).length() + (c - b).length() > 400.
            || !(0. ..=length * length).contains(&progress)
        {
            return Err("Use a road between 9 and 320 metres long with the bend between its ends.".into());
        }
        let path = self.samples();
        for points in path.windows(3) {
            let [a, b, c] = [points[0], points[1], points[2]].map(Point::vector);
            let u = b - a;
            let v = c - b;
            let turn = u.perp_dot(v).abs();
            if turn > 0.001 && u.length() * v.length() * (c - a).length() < 2. * turn * ROAD_HALF {
                return Err("This bend is too tight for the road width. Move the curve handle outwards.".into());
            }
        }
        for points in path.windows(2) {
            let a = points[0].vector();
            let b = points[1].vector();
            let side = (b - a).normalize_or_zero().perp() * ROAD_HALF;
            if ![a + side, a - side, b + side, b - side].into_iter().all(|v| Point::from(v).inside(extent + 0.01)) {
                return Err("The road edges must stay inside the settlement.".into());
            }
        }
        Ok(())
    }
}

fn nearest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let delta = b - a;
    let length = delta.length_squared();
    if length <= 0.0001 { return a; }
    a + delta * ((p - a).dot(delta) / length).clamp(0., 1.)
}

fn segment_gap(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f32 {
    let u = b - a;
    let v = d - c;
    let denominator = u.perp_dot(v);
    if denominator.abs() > 0.0001 {
        let offset = c - a;
        if (0. ..=1.).contains(&(offset.perp_dot(v) / denominator))
            && (0. ..=1.).contains(&(offset.perp_dot(u) / denominator))
        {
            return 0.;
        }
    }
    [(a, c, d), (b, c, d), (c, a, b), (d, a, b)].into_iter()
        .map(|(p, a, b)| p.distance(nearest_on_segment(p, a, b))).fold(f32::INFINITY, f32::min)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Road { pub id: u32, pub shape: RoadShape }

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Building {
    pub id: u32,
    pub pose: Pose,
    pub kind: BuildingKind,
    pub tier: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    next_id: u32,
    pub roads: Vec<Road>,
    pub buildings: Vec<Building>,
    #[serde(default)]
    pub frontages: BTreeMap<u32, super::zoning::Frontage>,
}

impl Default for Plan {
    fn default() -> Self { Self { next_id: 1, roads: Vec::new(), buildings: Vec::new(), frontages: BTreeMap::new() } }
}

struct Path { points: Vec<Point>, lo: Vec2, hi: Vec2 }

impl Path {
    fn new(shape: RoadShape) -> Self {
        let points = shape.samples();
        let (lo, hi) = points.iter().map(|p| p.vector())
            .fold((Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
                |(lo, hi), p| (lo.min(p), hi.max(p)));
        Self { points, lo, hi }
    }

    fn segments(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        self.points.windows(2).map(|p| (p[0].vector(), p[1].vector()))
    }

    fn nearest(&self, point: Vec2) -> Vec2 {
        self.segments().map(|(a, b)| nearest_on_segment(point, a, b))
            .min_by(|a, b| a.distance_squared(point).total_cmp(&b.distance_squared(point)))
            .unwrap()
    }

    fn meets(&self, other: &Self) -> bool {
        let gap = Vec2::splat(CONNECTION_GAP);
        (self.lo - gap).cmple(other.hi).all() && (other.lo - gap).cmple(self.hi).all()
            && self.segments().any(|(a, b)| other.segments().any(|(c, d)| segment_gap(a, b, c, d) <= CONNECTION_GAP))
    }

    fn fronts(&self, building: Footprint, distance: f32) -> bool {
        let reach = Vec2::splat(distance + building.half.length());
        building.centre.cmpge(self.lo - reach).all() && building.centre.cmple(self.hi + reach).all()
            && self.segments().any(|(a, b)| building.centre.cmpge(a.min(b) - reach).all()
                && building.centre.cmple(a.max(b) + reach).all() && building.distance_to_segment(a, b) < distance)
    }
}

impl Plan {
    pub fn next_object_id(&self) -> u32 { self.next_id }

    pub(super) fn ids_follow(&self, ids:&std::collections::BTreeSet<u32>)->bool { self.next_id > ids.last().copied().unwrap_or(0) && self.roads.len()<=MAX_ROADS }
    pub(super) fn add_road(&mut self, shape: RoadShape) {
        self.roads.push(Road { id: self.next_id, shape });
        self.next_id += 1;
    }

    pub(super) fn add_building(&mut self, pose: Pose, kind: BuildingKind, tier: u8) {
        self.buildings.push(Building { id: self.next_id, pose, kind, tier, appearance: None });
        self.next_id += 1;
    }

    pub(super) fn verify_budget(&self) -> Result<(), String> {
        if self.next_id == u32::MAX { return Err("The settlement has exhausted its construction IDs.".into()); }
        if self.roads.len() > 2048 || self.buildings.len() > MAX_BUILDINGS {
            return Err("The settlement exceeds its construction budget.".into());
        }
        Ok(())
    }

    pub fn snap(&self, point: Point, gate: Point) -> Point {
        let cursor = point.vector();
        let mut best = cursor;
        let mut gap = ROAD_SNAP * ROAD_SNAP;
        let mut try_point = |p: Vec2| {
            let distance = cursor.distance_squared(p);
            if distance < gap {
                best = p;
                gap = distance;
            }
        };
        try_point(gate.vector());
        for road in &self.roads {
            if road.shape.near(cursor, ROAD_SNAP) { try_point(Path::new(road.shape).nearest(cursor)); }
        }
        best.into()
    }

    pub fn building_at(&self, point: Point) -> Option<Building> {
        self.buildings.iter().rev().copied().find(|b| b.kind.footprint(b.pose).contains(point))
    }

    pub fn road_at(&self, point: Point) -> Option<Road> {
        let p = point.vector();
        self.roads.iter().filter(|r| r.shape.near(p, ROAD_HALF + 1.)).map(|road| (*road, Path::new(road.shape).nearest(p).distance(p)))
            .filter(|(_, gap)| *gap <= ROAD_HALF + 1.)
            .min_by(|a, b| a.1.total_cmp(&b.1)).map(|(road, _)| road)
    }

    pub(super) fn building_clear(&self, footprint: Footprint, ignore: Option<u32>) -> bool {
        !self.buildings.iter().any(|b| Some(b.id) != ignore && footprint.overlaps(b.kind.footprint(b.pose)))
            && !self.roads.iter().any(|r| r.shape.near(footprint.centre, footprint.half.length() + ROAD_HALF)
                && Path::new(r.shape).fronts(footprint, ROAD_HALF - 0.01))
    }

    pub(super) fn road_clear(&self, shape: RoadShape, ignore: Option<u32>, allow_overlap: bool) -> Result<(), String> {
        let path = Path::new(shape);
        if self.roads.iter().any(|road| {
            if Some(road.id) == ignore { return false; }
            let (lo, hi) = road.shape.bounds();
            if (lo - Vec2::ONE).cmpgt(path.hi).any() || (hi + Vec2::ONE).cmplt(path.lo).any() { return false; }
            let old = Path::new(road.shape);
            // Block duplicate alignments, while intersections and branches
            // remain legal when they touch for only part of a road.
            let on = |a: &Path, b: &Path| a.points.iter().all(|p| b.nearest(p.vector()).distance_squared(p.vector()) < 0.25);
            on(&path, &old) || on(&old, &path)
        }) {
            return Err("A road already follows this alignment.".into());
        }
        if !allow_overlap && self.buildings.iter().any(|b| path.fronts(b.kind.footprint(b.pose), ROAD_HALF - 0.01)) {
            return Err("The road crosses a building clearance. Move the route or enable clipping.".into());
        }
        Ok(())
    }

    pub fn access(&self, gate: Point) -> Vec<bool> {
        let paths: Vec<_> = self.roads.iter().map(|r| Path::new(r.shape)).collect();
        let mut reached = vec![false; paths.len()];
        let mut queue = VecDeque::new();
        for (i, path) in paths.iter().enumerate() {
            if path.nearest(gate.vector()).distance(gate.vector()) <= CONNECTION_GAP {
                reached[i] = true;
                queue.push_back(i);
            }
        }
        while let Some(i) = queue.pop_front() {
            for (j, next) in paths.iter().enumerate() {
                if !reached[j] && paths[i].meets(next) {
                    reached[j] = true;
                    queue.push_back(j);
                }
            }
        }
        self.buildings.iter().map(|building| {
            let footprint = building.kind.footprint(building.pose);
            paths.iter().zip(&reached).any(|(path, reached)| *reached && path.fronts(footprint, FRONTAGE))
        }).collect()
    }
}
