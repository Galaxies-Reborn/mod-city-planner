use city_planner_rules::frontier_city::{City, LandscapeTool, Settings, plan::Point};

#[test]
fn an_existing_city_can_grade_and_restore_its_original_surface() {
    let city = City::new(Settings::default(), 42).unwrap();
    let mut old = serde_json::to_value(&city).unwrap();
    old.as_object_mut().unwrap().remove("landscape");
    let mut restored: City = serde_json::from_value(old).unwrap();
    let vertex = Point::new(288., 384.);
    let before = restored.surface_height(vertex);
    let neighbour = Point::new(336., 384.);
    let neighbour_height = restored.surface_height(neighbour);
    restored.landscape_edit(LandscapeTool::Raise, vertex).unwrap();
    assert_eq!(restored.surface_height(vertex), before + 2.);
    assert_eq!(restored.surface_height(neighbour), neighbour_height);
    let mut resumed: City = serde_json::from_slice(&serde_json::to_vec(&restored).unwrap()).unwrap();
    resumed.landscape_edit(LandscapeTool::Lower, vertex).unwrap();
    assert_eq!(resumed.surface_height(vertex), before);
    assert_eq!(resumed.credits, city.credits - 50);
    assert_eq!(resumed.landscape.grade_revision, 2);
    assert_eq!(serde_json::to_value(resumed.landscape).unwrap()["heights"], serde_json::json!({}));
}
