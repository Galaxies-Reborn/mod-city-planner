use city_planner_rules::frontier_city::{Action, DayOutcome, Threat, challenge::{Run, SEASON, Tier}, plan::{Point, RoadShape}};

#[test]
fn tiers_define_fixed_starts_and_solo_rules() {
    let tiers = Tier::ALL.map(|tier| Run::start(tier).unwrap());
    assert!(Tier::from_code(4).is_err());
    assert_eq!(tiers.each_ref().map(|city| city.settings.threat), [Threat::Peaceful, Threat::Standard, Threat::Hostile]);
    for (tier, city) in Tier::ALL.into_iter().zip(tiers) {
        assert_eq!(city.seed, tier.rules().seed);
        assert_eq!(city.credits, tier.rules().funds);
        assert_eq!(city.day, 0);
        let run = city.challenge.unwrap();
        assert_eq!(run.season, SEASON);
        assert_eq!(run.tier, tier);
        let at = Point::new(600., 1100.);
        assert!(run.allow(&Action::Road { shape: RoadShape::straight(at, Point::new(600., 1000.)), allow_overlap: true }).is_err());
        assert!(run.allow(&Action::Invite { identity: "guest".into() }).is_err());
        assert!(run.allow(&Action::Advance).is_ok());
    }
}

#[test]
fn day_limit_locks_a_calculated_result_and_requires_a_healthy_city() {
    let mut city = Run::start(Tier::Bronze).unwrap();
    city.census.population = 45;
    city.census.jobs = 35;
    city.census.water = 16;
    city.census.power = 16;
    city.census.utility_demand = 15;
    city.day = 17;
    assert!(Run::record_day(&mut city, 0, &DayOutcome { shipments: vec![3, 8], repelled_raid: true }).is_none());
    city.day += 1;
    city.raid += 1;
    let score = Run::record_day(&mut city, 0, &DayOutcome::default()).unwrap();
    assert_eq!(score.points, 4500 + 1225 + 60 + 240 - 320);
    assert!(score.qualified);
    let run = city.challenge.as_ref().unwrap();
    assert!(run.allow(&Action::Advance).is_err());
    city.credits = -1;
    assert!(!run.score(&city).qualified);
    assert_eq!(run.result, Some(score));
}
