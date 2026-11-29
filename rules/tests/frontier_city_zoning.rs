use city_planner_rules::frontier_city::{
    City, Facility, Settings, Zone,
    plan::{BuildingKind, Point, Pose, RoadShape},
};

fn town() -> City { City::new(Settings::default(), 0xabcd).unwrap() }

fn point(x: f32, z: f32) -> Point { Point::new(x, z) }

#[test]
fn circular_brush_fills_only_clear_frontages_and_charges_once() {
    let mut city = town();
    let centre = point(632., 1040.);
    let zone = Zone::Residential;
    assert!(city.preview_zone(zone, centre, 120., false).is_err());
    assert!(city.preview_zone(zone, centre, f32::NAN, true).is_err());
    city.place_road(RoadShape {
        start: city.entrance(), control: point(690., 1070.), end: point(650., 947.),
    }, false).unwrap();

    let sites = city.preview_zone(zone, centre, 109., false).unwrap();
    assert!(sites.len() >= 5, "{} available frontages", sites.len());
    assert!(sites.iter().any(|site| site.frontage.opposite));
    assert!(sites.iter().any(|site| !site.frontage.opposite));
    for (index, site) in sites.iter().enumerate() {
        assert!(site.pose.at.vector().distance(centre.vector()) <= 109.);
        let kind = BuildingKind::District(zone);
        assert!(sites[..index].iter().all(|other| !kind.footprint(site.pose).overlaps(kind.footprint(other.pose))));
    }
    let credits = city.credits;
    city.zone_circle(zone, centre, 109., false).unwrap();
    assert_eq!(city.plan.frontages.len(), sites.len());
    assert_eq!(city.credits, credits - 80 * sites.len() as i64);
    assert!(city.plan.access(city.entrance()).into_iter().all(|online| online));
    assert!(city.zone_circle(Zone::Commercial, centre, 109., true).is_err());
    assert_eq!(city.credits, credits - 80 * sites.len() as i64);
}

#[test]
fn bending_moves_the_same_districts_and_preserves_manual_edits() {
    let mut city = town();
    city.place_road(RoadShape::straight(city.entrance(), point(600., 928.)), false).unwrap();
    city.zone_circle(Zone::Industrial, point(600., 1024.), 114., false).unwrap();
    let road = city.plan.roads[0];
    let older = city.plan.buildings.clone();
    let anchors = city.plan.frontages.clone();
    city.reshape_road(road.id, point(621., 1025.), false).unwrap();
    assert_eq!(anchors, city.plan.frontages);
    assert_eq!(older.len(), city.plan.buildings.len());
    for (old, new) in older.iter().zip(&city.plan.buildings) {
        assert_eq!((old.id, old.tier, old.kind), (new.id, new.tier, new.kind));
        assert_ne!(old.pose.at, new.pose.at);
    }
    assert!(city.plan.buildings.iter().zip(older).any(|(new, old)| (new.pose.heading - old.pose.heading).abs() > 2.));

    let manual = city.plan.buildings[0].id;
    let manual_pose = Pose { at: point(725., 1035.), heading: 23. };
    city.move_building(manual, manual_pose, false).unwrap();
    assert!(!city.plan.frontages.contains_key(&manual));
    city.reshape_road(road.id, point(640., 1025.), false).unwrap();
    assert_eq!(city.plan.buildings[0].pose, manual_pose);
    let buildings = city.plan.buildings.clone();
    let credits = city.credits;
    assert!(city.reshape_road(road.id, point(900., 1400.), false).is_err());
    assert_eq!(city.plan.buildings, buildings);
    assert_eq!(city.credits, credits);
    city.clear(road.id).unwrap();
    assert!(city.plan.frontages.is_empty());
    assert_eq!(city.plan.buildings, buildings);
}

#[test]
fn serviced_brush_districts_develop_in_place() {
    let mut city = town();
    city.place_road(RoadShape::straight(city.entrance(), point(600., 928.)), false).unwrap();
    for (facility, x) in [(Facility::Moisture, 573.), (Facility::Power, 627.)] {
        city.build(BuildingKind::Facility(facility), Pose { at: point(x, 1110.), heading: 90. }, false).unwrap();
    }
    city.zone_circle(Zone::Residential, point(600., 970.), 51., false).unwrap();
    city.zone_circle(Zone::Commercial, point(575., 1050.), 42., false).unwrap();
    let anchors = city.plan.frontages.clone();
    assert!(anchors.len() > 2);
    city.advance().unwrap();
    assert_eq!(city.plan.frontages, anchors);
    assert!(city.plan.buildings.iter().all(|building| building.tier == 1));
    assert!(city.census.population > 0 && city.census.jobs > 0);
    let reloaded: City = serde_json::from_str(&serde_json::to_string(&city).unwrap()).unwrap();
    assert_eq!(reloaded.plan.frontages, anchors);
}
