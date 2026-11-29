//! Interactive drafting. The authority runs the same geometric checks again
//! before it changes the city and its treasury.
use super::art::Preview;
use city_planner_rules::frontier_city::{Action, City, Tool, plan::{Building, BuildingKind, Point, Pose, Road, RoadShape}};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Draft {
    #[default]
    Empty,
    RoadStart(Point),
    RoadEnds { start: Point, end: Point },
    Building(Building),
    Road(Road),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cursor {
    pub at: Point,
    pub tool: Tool,
    pub draft: Draft,
    pub heading: f32,
    pub clipping: bool,
    pub appearance: Option<u64>,
    pub snap: bool,
    pub revision: u32,
    pub brush_radius: Option<f32>,
}

pub struct Proposal {
    pub preview: Preview,
    pub outcome: Result<Step, String>,
    pub hint: Option<String>,
}

#[derive(Clone)]
pub enum Step {
    Draft(Draft),
    Submit(Action),
    Ignore,
}

impl Draft {
    pub fn hint(self, tool: Tool) -> &'static str {
        match self {
            Self::RoadStart(_) => "Choose the end of the road. Hold Alt for precise endpoints.",
            Self::RoadEnds { .. } => "Move the pointer to bend the road. Click to confirm the curve.",
            Self::Building(_) => "Move the building or rotate it with Q and E. Click to confirm.",
            Self::Road(_) => "Move the curve handle and click to reshape the road.",
            Self::Empty => match tool {
                Tool::Road => "Click a start and an end. Roads snap to nearby streets.",
                Tool::Curve => "Click the start and end, then move the pointer to bend the road.",
                Tool::Build(_) | Tool::Zone(_) => "Choose a position. Q and E rotate the footprint.",
                Tool::Landscape(tool) => tool.hint(),
                Tool::Move => "Select a building to move or a road to reshape.",
                Tool::Clear => "Select a building or road to remove.",
            },
        }
    }
}

impl Cursor {
    fn building(self, city: &City, kind: BuildingKind, existing: Option<u32>) -> Proposal {
        let pose = Pose { at: self.at, heading: self.heading };
        let action = match existing {
            Some(id) => Action::MoveBuilding { id, pose, allow_overlap: self.clipping },
            None => Action::Build { kind, pose, allow_overlap: self.clipping, appearance: self.appearance },
        };
        let outcome = city.validate_placement(kind, pose, existing, self.clipping, match self.draft { Draft::Building(b) => b.appearance, _ => self.appearance })
            .map(|_| Step::Submit(action));
        Proposal { preview: Preview::Building(kind, pose), outcome, hint: None }
    }

    fn road(self, city: &City, shape: RoadShape, existing: Option<Road>) -> Proposal {
        if shape.start.vector().distance_squared(shape.end.vector()) < 0.5 {
            return Proposal {
                preview: Preview::Point(shape.end), outcome: Ok(Step::Ignore),
                hint: Some("Move the pointer away from the start.".into()),
            };
        }
        let cost = (shape.cost() - existing.map_or(0, |r| r.shape.cost())).max(0);
        let action = match existing {
            Some(road) => Action::ReshapeRoad { id: road.id, control: shape.control, allow_overlap: self.clipping },
            None => Action::Road { shape, allow_overlap: self.clipping },
        };
        let outcome = city.validate_road(shape, existing.map(|r| r.id), self.clipping)
            .map(|_| Step::Submit(action));
        Proposal { preview: Preview::Road(shape), outcome, hint: Some(format!("{cost} credits for this route")) }
    }

    fn zone(self, city: &City, zone: city_planner_rules::frontier_city::Zone, radius: f32) -> Proposal {
        let sites = city.preview_zone(zone, self.at, radius, self.clipping);
        let (poses, outcome, hint) = match sites {
            Ok(sites) => {
                let count = sites.len();
                let poses = sites.into_iter().map(|site| site.pose).collect();
                let action = Action::ZoneCircle { zone, centre: self.at, radius, allow_overlap: self.clipping };
                (poses, Ok(Step::Submit(action)), Some(format!("{count} roadside districts / {} credits", 80 * count)))
            }
            Err(error) => (Vec::new(), Err(error), None),
        };
        Proposal { preview: Preview::Brush { zone, centre: self.at, radius, poses }, outcome, hint }
    }

    pub fn propose(self, city: &City) -> Proposal {
        let mark = |at, step| Proposal { preview: Preview::Point(at), outcome: Ok(step), hint: None };
        let endpoint = || {
            if self.snap { city.plan.snap(self.at, city.entrance()) } else { self.at }
        };
        match (self.draft, self.tool) {
            (Draft::Empty, Tool::Road | Tool::Curve) => {
                let at = endpoint();
                mark(at, Step::Draft(Draft::RoadStart(at)))
            }
            (Draft::RoadStart(start), Tool::Road) => self.road(city, RoadShape::straight(start, endpoint()), None),
            (Draft::RoadStart(start), Tool::Curve) => {
                let end = endpoint();
                let straight = RoadShape::straight(start, end);
                let outcome = straight.validate(city.extent()).map(|_| Step::Draft(Draft::RoadEnds { start, end }));
                Proposal {
                    preview: if start == end { Preview::Point(end) } else { Preview::Road(straight) },
                    outcome, hint: None,
                }
            }
            (Draft::RoadEnds { start, end }, Tool::Curve) => {
                self.road(city, RoadShape { start, end, control: self.at }, None)
            }
            (Draft::Building(building), Tool::Move) => self.building(city, building.kind, Some(building.id)),
            (Draft::Road(road), Tool::Move) => {
                self.road(city, RoadShape { control: self.at, ..road.shape }, Some(road))
            }
            (_, Tool::Zone(zone)) => match self.brush_radius {
                Some(radius) => self.zone(city, zone, radius),
                None => self.building(city, BuildingKind::District(zone), None),
            },
            (_, Tool::Landscape(tool)) => mark(self.at, Step::Submit(Action::Landscape { tool, at: self.at })),
            (_, Tool::Build(facility)) => self.building(city, BuildingKind::Facility(facility), None),
            (_, Tool::Move | Tool::Clear) => {
                let clear = self.tool == Tool::Clear;
                if let Some(building) = city.structure_at(self.at) {
                    let step = if clear { Step::Submit(Action::Clear { id: building.id }) } else { Step::Draft(Draft::Building(building)) };
                    Proposal { preview: Preview::Building(building.kind, building.pose), outcome: Ok(step), hint: None }
                } else if let Some(road) = city.plan.road_at(self.at) {
                    let step = if clear { Step::Submit(Action::Clear { id: road.id }) } else { Step::Draft(Draft::Road(road)) };
                    Proposal { preview: Preview::Road(road.shape), outcome: Ok(step), hint: None }
                } else { mark(self.at, Step::Ignore) }
            }
            _ => mark(self.at, Step::Ignore),
        }
    }
}
