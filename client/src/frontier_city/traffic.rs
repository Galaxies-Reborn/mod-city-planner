use super::*;
use city_planner_rules::frontier_city::plan::Building;

/// Sample each road once per layout change. Bounds prune distant frontage and junction searches.
pub(super) struct Street {
    pub road: Road,
    line: Vec<Vec2>,
    lo: Vec2,
    hi: Vec2,
    addresses: Vec<(Building, usize, bool)>,
    pub demand: usize,
}

impl Street {
    fn contains(&self, p: Vec2, padding: f32) -> bool {
        p.cmpge(self.lo - Vec2::splat(padding)).all()
            && p.cmple(self.hi + Vec2::splat(padding)).all()
    }

    fn nearest(&self, p: Vec2) -> (f32, usize, bool) {
        self.line
            .windows(2)
            .enumerate()
            .map(|(i, s)| {
                let d = s[1] - s[0];
                let t = ((p - s[0]).dot(d) / d.length_squared().max(0.0001)).clamp(0., 1.);
                let offset = p - s[0].lerp(s[1], t);
                (
                    offset.length_squared(),
                    i + usize::from(t > 0.5),
                    d.perp_dot(offset) < 0.,
                )
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
    }

    pub fn walk(&self, city: &City, slot: usize) -> Vec<Vec3> {
        for side in [slot % 2 == 1, slot % 2 == 0] {
            let doors: Vec<_> = self
                .addresses
                .iter()
                .filter(|(_, _, s)| *s == side)
                .collect();
            if doors.len() < 2 {
                continue;
            }
            let (first, a, _) = *doors[slot % (doors.len() - 1)];
            let (last, b, _) = **doors.last().unwrap();
            if a == b {
                continue;
            }
            let door = |building: Building, i: usize| {
                let at = building.pose.at.vector();
                ground(
                    city,
                    at + (self.line[i] - at).normalize_or_zero()
                        * (building.kind.dimensions()[1] * 0.5),
                    0.15,
                )
            };
            let mut path = vec![door(first, a)];
            for i in a..=b {
                let tangent =
                    self.line[(i + 1).min(self.line.len() - 1)] - self.line[i.saturating_sub(1)];
                let offset = tangent.normalize_or_zero().perp() * (ROAD_HALF + 1.4);
                path.push(ground(
                    city,
                    self.line[i] + if side { -offset } else { offset },
                    0.22,
                ));
            }
            path.push(door(last, b));
            return path;
        }
        Vec::new()
    }
}

pub(super) fn districts(city: &City) -> Vec<Street> {
    let mut streets: Vec<_> = city
        .plan
        .roads
        .iter()
        .map(|&road| {
            let line: Vec<_> = road
                .shape
                .samples()
                .into_iter()
                .map(|p| p.vector())
                .collect();
            let lo = line.iter().copied().reduce(Vec2::min).unwrap();
            let hi = line.iter().copied().reduce(Vec2::max).unwrap();
            Street {
                road,
                line,
                lo,
                hi,
                addresses: vec![],
                demand: 0,
            }
        })
        .collect();
    let ids: BTreeMap<_, _> = streets
        .iter()
        .enumerate()
        .map(|(i, r)| (r.road.id, i))
        .collect();
    for &b in city.plan.buildings.iter().filter(|b| b.tier > 0) {
        let at = b.pose.at.vector();
        let owner = city
            .plan
            .frontages
            .get(&b.id)
            .and_then(|f| ids.get(&f.road))
            .copied();
        let reach = 43. + 0.5 * Vec2::from_array(b.kind.dimensions()).length();
        let address = if let Some(i) = owner {
            Some((i, streets[i].nearest(at)))
        } else {
            streets
                .iter()
                .enumerate()
                .filter(|(_, s)| s.contains(at, reach))
                .map(|(i, s)| (i, s.nearest(at)))
                .filter(|(_, hit)| hit.0 <= reach * reach)
                .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
        };
        if let Some((i, (_, point, side))) = address {
            streets[i].addresses.push((b, point, side));
            streets[i].demand += usize::from(b.tier);
        }
    }
    for s in &mut streets {
        s.addresses.sort_by_key(|(b, i, _)| (*i, b.id));
    }
    streets
}

// Includes snapped endpoints, T junctions and crossings in the middle of both chords.
fn junction(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<Vec2> {
    let (u, v) = (b - a, d - c);
    let cross = u.perp_dot(v);
    if cross.abs() > 0.00001 {
        let t = (c - a).perp_dot(v) / cross;
        let s = (c - a).perp_dot(u) / cross;
        if (0. ..=1.).contains(&t) && (0. ..=1.).contains(&s) {
            return Some(a + t * u);
        }
    }
    for (p, x, y) in [(a, c, d), (b, c, d), (c, a, b), (d, a, b)] {
        let e = y - x;
        let near = x + e * ((p - x).dot(e) / e.length_squared().max(0.0001)).clamp(0., 1.);
        if near.distance_squared(p) <= 0.35 * 0.35 {
            return Some((near + p) * 0.5);
        }
    }
    None
}

/// A bounded itinerary can traverse a row of blocks before turning onto a cross street.
pub(super) fn drive(
    city: &City,
    street: &Street,
    streets: &[Street],
    slot: usize,
) -> (Vec<Vec3>, Vec<(usize, u32, u32)>) {
    let mut current = street;
    let mut remaining = street.line.clone();
    let mut visited = vec![street.road.id];
    let mut line = Vec::new();
    let mut crossings = Vec::new();
    for hop in 0..3 {
        let mut choices = Vec::new();
        for next in streets {
            if visited.contains(&next.road.id)
                || (current.lo - Vec2::splat(0.35)).cmpgt(next.hi).any()
                || (next.lo - Vec2::splat(0.35)).cmpgt(current.hi).any()
            {
                continue;
            }
            'segments: for (i, a) in remaining.windows(2).enumerate() {
                if !next.contains(a[0], a[0].distance(a[1]) + 0.35) {
                    continue;
                }
                for (j, b) in next.line.windows(2).enumerate() {
                    let Some(at) = junction(a[0], a[1], b[0], b[1]) else {
                        continue;
                    };
                    if hop > 0 && at.distance(remaining[0]) < ROAD_HALF * 2. {
                        continue;
                    }
                    let turn = (a[1] - a[0])
                        .normalize_or_zero()
                        .perp_dot((b[1] - b[0]).normalize_or_zero())
                        .abs()
                        > 0.33;
                    choices.push((
                        !turn,
                        std::cmp::Reverse(next.demand),
                        next.road.id,
                        next,
                        i,
                        j,
                        at,
                    ));
                    break 'segments;
                }
            }
        }
        choices.sort_by_key(|c| (c.0, c.1, c.2));
        if choices.is_empty() {
            break;
        }
        let (_, _, _, other, i, j, at) = choices[slot % choices.len()];
        let arm = |road: &[Vec2], i: usize| {
            if at.distance_squared(road[0]) >= at.distance_squared(*road.last().unwrap()) {
                road[..=i].to_vec()
            } else {
                road[i + 1..].iter().rev().copied().collect()
            }
        };
        let mut approach = if hop == 0 {
            arm(&remaining, i)
        } else {
            remaining[..=i].to_vec()
        };
        let mut exit = arm(&other.line, j);
        approach.retain(|p| p.distance_squared(at) > 0.25);
        exit.retain(|p| p.distance_squared(at) > 0.25);
        if approach.is_empty() || exit.is_empty() {
            break;
        }
        let incoming = *approach.last().unwrap();
        let outgoing = *exit.last().unwrap();
        line.extend(approach);
        let radius = (ROAD_HALF * 0.70)
            .min(incoming.distance(at) * 0.8)
            .min(outgoing.distance(at) * 0.8);
        let start = at + (incoming - at).normalize_or_zero() * radius;
        let finish = at + (outgoing - at).normalize_or_zero() * radius;
        crossings.push((line.len() + 3, current.road.id, other.road.id));
        for k in 0..=6 {
            let t = k as f32 / 6.;
            line.push(start.lerp(at, t).lerp(at.lerp(finish, t), t));
        }
        exit.reverse();
        remaining = exit;
        current = other;
        visited.push(other.road.id);
    }
    line.extend(remaining);
    (
        line.into_iter().map(|p| ground(city, p, 1.3)).collect(),
        crossings,
    )
}
