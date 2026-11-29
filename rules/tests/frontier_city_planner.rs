use city_planner_rules::frontier_city::{
    Facility,
    plan::{BuildingKind, Point, Pose},
    planner::{Charter, Site, TIERS},
};

fn founded(tier: u8) -> Charter {
    Charter::found(
        Site {
            planet: "naboo".into(),
            east: -1832,
            north: 2743,
            tier,
            terrain_sha256: "a".repeat(64),
            environment_family: 32,
            region: None,
        },
        "Lake Settlement".into(),
    )
    .unwrap()
}

#[test]
fn rank_bounds_and_world_axes_survive_serialization() {
    for (index, (_, radius)) in TIERS.iter().enumerate() {
        let charter = founded(index as u8 + 1);
        assert_eq!(charter.site.radius(), *radius);
        assert_eq!(charter.site.world(Point::new(585., 573.)), [-1841., 2740.]);
        let source = serde_json::to_string(&charter).unwrap();
        let restored: Charter = serde_json::from_str(&source).unwrap();
        let city = restored.city().unwrap();
        assert_eq!(
            serde_json::to_string(&city.charter().unwrap()).unwrap(),
            source
        );
        let kind = BuildingKind::Facility(Facility::Garden);
        let outside = Pose {
            at: Point::new(576. + radius - 3., 576.),
            heading: 45.,
        };
        assert!(
            city.validate_placement(kind, outside, None, true, Some(42))
                .is_err()
        );
    }
}

#[test]
fn restore_requires_the_original_hall_and_consistent_object_ids() {
    let original = founded(2);
    let mut moved = original.clone();
    moved.plan.buildings[0].pose.at.x += 1.;
    assert!(moved.city().is_err());
    let mut duplicate = original.clone();
    duplicate.plan.buildings.push(original.plan.buildings[0]);
    assert!(duplicate.city().is_err());
    let mut wrong_template = original;
    wrong_template.plan.buildings[0].appearance = None;
    assert!(wrong_template.city().is_err());
}

#[test]
fn charter_enforces_deed_rank_planet_and_geometry_and_preserves_treasury() {
    use city_planner_rules::frontier_city::planner::{STRUCTURES, STRUCTURE_KIND};
    let mut city = founded(1).city().unwrap();
    let select = |suffix: &str| STRUCTURES.iter().find(|s| s.path.ends_with(suffix)).unwrap().id;
    let home = select("/shared_player_house_naboo_small_style_01.iff");
    let wrong_planet = select("/shared_player_house_tatooine_small_style_01.iff");
    let bank = select("/shared_bank_naboo.iff");
    let outside_hall = Pose { at: Point::new(660., 576.), heading: 90. };
    let before = city.credits;
    for id in [bank, wrong_planet, 123] {
        assert!(city.build_with_appearance(STRUCTURE_KIND, outside_hall, false, Some(id)).is_err());
    }
    city.build_with_appearance(STRUCTURE_KIND, outside_hall, false, Some(home)).unwrap();
    assert!(city.build_with_appearance(STRUCTURE_KIND, outside_hall, true, Some(home)).is_err());
    assert!(city.clear(1).is_err());
    let saved = city.charter().unwrap();
    assert!(saved.clone().city().is_ok());
    let mut spoofed = saved;
    spoofed.plan.buildings[1].appearance = Some(123);
    assert!(spoofed.city().is_err());
    city.clear(2).unwrap();
    assert_eq!(city.credits, before);
}
