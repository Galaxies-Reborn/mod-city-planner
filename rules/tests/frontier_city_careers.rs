use city_planner_rules::frontier_city::{
    City, Facility, Settings, Threat, Zone,
    career::{Career, Event, Progress},
    plan::{BuildingKind, Point, Pose, RoadShape},
};

fn road_served_city() -> City {
    let mut city = City::new(Settings::default(), 12).unwrap();
    city.place_road(RoadShape::straight(city.entrance(), Point::new(600., 940.)), false).unwrap();
    city
}

fn settlement() -> City {
    let mut city = road_served_city();
    build(&mut city, BuildingKind::Facility(Facility::Power), 632., 1090.);
    build(&mut city, BuildingKind::Facility(Facility::Moisture), 574., 1050.);
    city
}

fn build(city: &mut City, kind: BuildingKind, x: f32, z: f32) -> Event<'static> {
    city.build(kind, Pose { at: Point::new(x, z), heading: 0. }, false).unwrap();
    Event::Build(city.plan.buildings.last().unwrap().id, kind)
}

fn observe(progress: &mut Progress, city: &City, event: Event<'_>) {
    progress.observe(city, &city.plan.access(city.entrance()), event);
}

fn advance(city: &mut City, progress: &mut Progress) {
    let outcome = city.advance().unwrap();
    observe(progress, city, Event::Advance(&outcome));
}

#[test]
fn only_the_actor_gets_credit_for_trade_and_awards_are_durable() {
    let mut city = settlement();
    let mut transit = Progress::new(Career::TransitTrade);
    let mut another = Progress::new(Career::TransitTrade);
    let depot = BuildingKind::Facility(Facility::Trade);
    let project = build(&mut city, depot, 635., 1030.);
    observe(&mut transit, &city, project);
    observe(&mut another, &city, Event::Edit);
    assert_eq!(transit.xp(), 25);
    assert_eq!(another.xp(), 0);

    city.trade(false).unwrap();
    observe(&mut transit, &city, Event::Edit);
    city.trade(true).unwrap();
    observe(&mut transit, &city, Event::Export);
    assert_eq!(transit.xp(), 25);

    city.trade(false).unwrap();
    observe(&mut transit, &city, Event::Import);
    city.trade(true).unwrap();
    observe(&mut transit, &city, Event::Export);
    observe(&mut transit, &city, Event::Export);
    assert_eq!(transit.xp(), 100);
    let old_site = transit.site.unwrap();
    city.clear(old_site).unwrap();
    observe(&mut transit, &city, Event::Edit);
    assert_eq!(transit.site, None);
    let replacement = build(&mut city, depot, 638., 1030.);
    observe(&mut transit, &city, replacement);
    assert_ne!(transit.site.unwrap(), old_site);
    assert_eq!(transit.xp(), 100);
}

#[test]
fn housing_requires_distinct_consecutive_days_at_an_eligible_site() {
    let mut city = settlement();
    let mut housing = Progress::new(Career::HousingPlanning);
    let event = build(&mut city, BuildingKind::District(Zone::Residential), 631., 1000.);
    observe(&mut housing, &city, event);
    advance(&mut city, &mut housing);
    assert_eq!(housing.xp(), 25);
    assert_eq!(housing.housing_days, 0);
    let outcome = city.advance().unwrap();
    for _ in 0..2 { observe(&mut housing, &city, Event::Advance(&outcome)); }
    assert_eq!(housing.housing_days, 1);

    // A builder misses two days between observations, as on a re-invite.
    city.advance().unwrap();
    advance(&mut city, &mut housing);
    assert_eq!(housing.housing_days, 1);
    for _ in 0..2 {
        advance(&mut city, &mut housing);
    }
    assert!(housing.complete);
    assert!(housing.qualifies_for_team_charter(&city, &city.plan.access(city.entrance())));
    assert_eq!(housing.xp(), 100);
    housing.charter = true;
    let mut saved = serde_json::to_value(&housing).unwrap();
    saved.as_object_mut().unwrap().remove("details");
    let restored: Progress = serde_json::from_value(saved).unwrap();
    assert_eq!(restored, housing);
    assert_eq!(restored.xp(), 150);
}

#[test]
fn utility_surplus_and_factory_cargo_are_attributed_to_the_builder() {
    let mut city = road_served_city();
    let mut utilities = Progress::new(Career::UtilitiesIndustry);
    for (kind, x, z) in [
        (BuildingKind::Facility(Facility::Moisture), 573., 1060.),
        (BuildingKind::Facility(Facility::Power), 636., 1090.),
        (BuildingKind::District(Zone::Industrial), 770., 990.),
    ] {
        let event = build(&mut city, kind, x, z);
        observe(&mut utilities, &city, event);
    }
    build(&mut city, BuildingKind::District(Zone::Residential), 630., 1000.);
    build(&mut city, BuildingKind::District(Zone::Industrial), 560., 1000.);
    for _ in 0..3 { advance(&mut city, &mut utilities); }
    assert!(city.cargo > 0);
    assert_eq!(utilities.details.service_days, 3);
    assert!(!utilities.details.shipment);
    assert_eq!(utilities.xp(), 25);

    let power = utilities.details.power_project.unwrap();
    city.move_building(power, Pose { at: Point::new(760., 1090.), heading: 0. }, false).unwrap();
    observe(&mut utilities, &city, Event::Edit);
    assert_eq!(utilities.details.service_days, 0);
    city.move_building(power, Pose { at: Point::new(636., 1090.), heading: 0. }, false).unwrap();
    city.move_building(utilities.details.factory.unwrap(), Pose { at: Point::new(566., 953.), heading: 0. }, false).unwrap();
    for _ in 0..3 { advance(&mut city, &mut utilities); }
    assert!(utilities.details.shipment);
    assert_eq!(utilities.xp(), 100);
}

#[test]
fn limited_workforce_rotates_shipments_and_full_storage_stops_credit() {
    let mut city = settlement();
    build(&mut city, BuildingKind::District(Zone::Residential), 630., 1000.);
    let mut factories = Vec::new();
    for z in [955., 995., 1090.] {
        build(&mut city, BuildingKind::District(Zone::Industrial), 560., z);
        factories.push(city.plan.buildings.last().unwrap().id);
    }
    assert_eq!(city.advance().unwrap().shipments, factories[..1]);
    assert_eq!(city.advance().unwrap().shipments, factories[1..]);
    assert_eq!(city.cargo, 3);

    city.cargo = 5000;
    assert!(city.advance().unwrap().shipments.is_empty());
    assert_eq!(city.cargo, 5000);
}

#[test]
fn clinic_coverage_requires_two_local_developed_neighborhoods_for_two_days() {
    let mut city = settlement();
    let mut civic = Progress::new(Career::CivicServices);
    let event = build(&mut city, BuildingKind::Facility(Facility::Clinic), 635., 940.);
    observe(&mut civic, &city, event);
    build(&mut city, BuildingKind::District(Zone::Residential), 629., 985.);
    build(&mut city, BuildingKind::District(Zone::Residential), 568., 1110.);
    let distant = city.plan.buildings.last().unwrap().id;
    for _ in 0..3 { advance(&mut city, &mut civic); }
    assert_eq!(civic.details.neighborhoods, 1);
    assert_eq!(civic.details.service_days, 0);
    assert_eq!(civic.xp(), 25);

    city.move_building(distant, Pose { at: Point::new(631., 1031.), heading: 0. }, false).unwrap();
    advance(&mut city, &mut civic);
    assert_eq!(civic.details.neighborhoods, 2);
    assert_eq!(civic.details.service_days, 1);
    advance(&mut city, &mut civic);
    assert_eq!(civic.xp(), 100);
}

#[test]
fn militia_distinguishes_a_breach_from_a_defense_and_supports_peaceful_drills() {
    let mut city = settlement();
    let mut militia = Progress::new(Career::MilitiaEmergency);
    build(&mut city, BuildingKind::District(Zone::Residential), 631., 1020.);
    let outpost = build(&mut city, BuildingKind::Facility(Facility::Militia), 570., 980.);
    observe(&mut militia, &city, outpost);
    city.day = 7;
    city.raid = 4;
    let breach = city.advance().unwrap();
    assert!(!breach.repelled_raid);
    observe(&mut militia, &city, Event::Advance(&breach));
    assert_eq!(militia.xp(), 25);

    build(&mut city, BuildingKind::Facility(Facility::Militia), 630., 965.);
    city.day = 15;
    let defense = city.advance().unwrap();
    assert!(defense.repelled_raid);
    observe(&mut militia, &city, Event::Advance(&defense));
    assert_eq!(militia.xp(), 100);

    city.settings.threat = Threat::Peaceful;
    let raids = city.raid;
    let mut peaceful = Progress::new(Career::MilitiaEmergency);
    observe(&mut peaceful, &city, outpost);
    advance(&mut city, &mut peaceful);
    assert_eq!(peaceful.xp(), 25);
    advance(&mut city, &mut peaceful);
    assert_eq!(peaceful.xp(), 100);
    assert_eq!(city.raid, raids);
}
