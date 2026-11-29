use city_planner_rules::frontier_city::{
    City, Facility, Lot, Settings, Zone,
    plan::{BuildingKind, Point, Pose, RoadShape},
};

const FARM: BuildingKind = BuildingKind::Facility(Facility::Moisture);
const HOUSE: BuildingKind = BuildingKind::District(Zone::Residential);

fn point(x: f32, z: f32) -> Point {
    Point::new(x, z)
}

fn pose(x: f32, z: f32, heading: f32) -> Pose {
    Pose { at: point(x, z), heading }
}

fn city() -> City {
    City::new(Settings::default(), 0xabcd).unwrap()
}

#[test]
fn rotated_buildings_can_share_an_axis_aligned_box_without_intersecting() {
    let mut city = city();
    city.build(FARM, pose(600., 1040., 45.), false).unwrap();
    city.build(FARM, pose(611., 1029., 45.), false).unwrap();
    let second = city.plan.buildings[1];
    let credits = city.credits;

    assert!(city.move_building(second.id, pose(609., 1031., 45.), false).unwrap_err().contains("overlaps"));
    assert_eq!(city.plan.buildings[1], second);
    assert_eq!(city.credits, credits);
    let clipped = pose(609.4, 1030.8, 60.);
    city.move_building(second.id, clipped, true).unwrap();
    assert_eq!(city.plan.buildings[1].pose, clipped);
    assert_eq!(city.plan.buildings[1].id, second.id);
    assert!(city.build(FARM, clipped, false).is_err());
    assert!(city.build(FARM, pose(1., 1030., 60.), true).is_err());
    assert!(city.build(FARM, Pose { at: city.entrance(), heading: 0. }, true).is_err());
    city.credits = 0;
    assert!(city.build(FARM, clipped, true).unwrap_err().contains("credits"));
}

#[test]
fn curve_junctions_connect_buildings_and_validate_the_swept_road() {
    let mut city = city();
    let shape = RoadShape {
        start: city.entrance(),
        control: point(680., 1090.),
        end: point(655., 1016.),
    };
    let initial = city.credits;
    city.place_road(shape, false).unwrap();
    assert_eq!(city.credits, initial - shape.cost());
    assert!(city.place_road(shape, true).unwrap_err().contains("alignment"));
    let crossing = RoadShape::straight(point(635., 1067.), point(768., 1067.));
    let road_edge = pose(727.4, 1060.5, 12.);
    city.build(FARM, road_edge, false).unwrap();
    assert!(city.place_road(crossing, false).unwrap_err().contains("clearance"));
    city.place_road(crossing, true).unwrap();
    assert_eq!(city.plan.access(city.entrance()), [true]);
    assert_eq!(city.census.water, 16);
    assert!(city.build(HOUSE, pose(744., 1067., 29.), false).unwrap_err().contains("overlaps"));
    let branch = city.plan.roads[1].id;
    city.reshape_road(branch, point(699., 1077.), true).unwrap();
    assert_eq!(city.plan.roads[1].id, branch);
    city.clear(city.plan.roads[0].id).unwrap();
    assert_eq!(city.plan.access(city.entrance()), [false]);
    assert_eq!(city.census.water, 0);
}

#[test]
fn legacy_city_migrates_once_and_keeps_progress() {
    let mut city = city();
    city.day = 6;
    city.credits = 2627;
    let (x, z) = city.gate();
    let mut lots = vec![Lot::Empty; usize::from(city.settings.width).pow(2)];
    lots[city.index(x, z)] = Lot::Road;
    lots[city.index(x, z - 1)] = Lot::Road;
    lots[city.index(x + 1, z - 1)] = Lot::Zone { zone: Zone::Residential, tier: 2 };
    let mut legacy = serde_json::to_value(&city).unwrap();
    legacy.as_object_mut().unwrap().remove("plan");
    legacy["lots"] = serde_json::to_value(lots).unwrap();
    let mut migrated: City = serde_json::from_value(legacy).unwrap();

    migrated.upgrade_layout().unwrap();
    assert_eq!(migrated.day, 6);
    assert_eq!(migrated.credits, 2627);
    assert_eq!(migrated.seed, city.seed);
    assert_eq!(migrated.plan.roads.len(), 1);
    assert_eq!(migrated.plan.buildings[0].tier, 2);
    assert_eq!(migrated.plan.buildings[0].pose, pose(648., 1080., 0.));
    assert_eq!(migrated.plan.access(migrated.entrance()), [true]);
    let state = serde_json::to_value(&migrated).unwrap();
    assert!(state.get("lots").is_none());
    migrated.upgrade_layout().unwrap();
    assert_eq!(state, serde_json::to_value(migrated).unwrap());
}

#[test]
fn selected_exterior_survives_role_assignment_movement_and_reload() {
    let mut city = City::new(Settings::default(), 17).unwrap();
    let residential = BuildingKind::District(Zone::Residential);
    let garden = BuildingKind::Facility(Facility::Garden);
    let exterior = Some(0xfedc_ba98_7654_3210);
    let home = Pose { at: Point::new(420.25, 300.75), heading: 37.6 };
    let park = Pose { at: Point::new(600., 400.), heading: 298.1 };
    city.build_with_appearance(residential, home, false, exterior).unwrap();
    city.build_with_appearance(garden, park, false, exterior).unwrap();
    let id = city.plan.buildings[1].id;
    assert!(city.move_building(id, home, false).is_err());
    city.move_building(id, home, true).unwrap();
    let saved: City = serde_json::from_str(&serde_json::to_string(&city).unwrap()).unwrap();
    assert_eq!(saved.plan.buildings[0].kind, residential);
    assert_eq!(saved.plan.buildings[1].kind, garden);
    for b in saved.plan.buildings {
        assert_eq!(b.appearance, exterior);
        assert_eq!(b.pose, home);
    }
}
