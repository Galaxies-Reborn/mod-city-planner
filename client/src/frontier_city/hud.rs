//! City planning HUD. The packaged display font also serves as the portable fallback.
use super::catalog::{Control, Library, PAGE};
use super::{ArtLoad, ButtonAction, Session};
use bevy::{prelude::*, ui::RelativeCursorPosition};
use city_planner_rules::frontier_city::{City, Facility, Tool, Zone};
use city_planner_rules::frontier_city::career::{
    CIVIC_DAYS, CIVIC_NEIGHBORHOODS, CIVIC_RADIUS, Career, DRILL_DAYS, HOUSING_DAYS,
    HOUSING_RESIDENTS, Progress, UTILITY_DAYS,
};
use city_planner_rules::frontier_city::plan::BuildingKind;
use city_planner_rules::frontier_city::challenge::Tier;

// Galaxies Reborn launcher colors: phoenix, ink, mist, flare and bronze panel edges.
const GOLD: Color = Color::srgb_u8(245,182,46);
const IVORY: Color = Color::srgb_u8(247,242,231);
const MUTED: Color = Color::srgb_u8(202,191,168);
const CYAN: Color = Color::srgb_u8(79,179,255);
const FRAME: Color = Color::srgb_u8(92,71,38);
const RULE: Color = Color::srgb_u8(60,47,26);
const PANEL: Color = Color::srgba_u8(24,18,9,249);

#[derive(Clone, Copy, Component)]
enum Section { Charter, Site, Inspection, Walk, Rotation, PlanetCatalog, Board, Lobby, Owner, ChooseCareer, ActiveCareer, Zoning, BrushOptions, Multiplayer,
    Challenges, ChallengeRun }

#[derive(Clone, Copy)]
enum Stat { Day, Treasury, Residents, Jobs, Water, Power, Cargo, Militia }

#[derive(Component)]
enum Label { MapZoom, FoundSite, Site,
    ActiveTool, Title, Role, Connection, Notice, Bulletin, Tool, Heading, Clipping, Auto, Defaults, City(usize), Metric(Stat),
    Career, Assignment, CareerStep, Charter,
    Inspection, CatalogToggle, CatalogSearch, CatalogGroup, CatalogRow(usize), ZoneMode, BrushRadius,
    Challenge(Tier), RankScope, RankIdentity, Standings, Run, RunGoal,
}

#[derive(Component)]
pub(super) struct ScrollPanel;

#[derive(Clone, Copy, Component)]
enum Style { Secondary, Primary, Tool(Color) }

struct Fonts { body: Handle<Font>, title: Handle<Font>, display: Handle<Font> }

impl Fonts {
    fn load(fonts: &mut Assets<Font>) -> Self {
        let root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from).map(|root| root.join("Fonts"));
        let display=fonts.add(Font::from_bytes(include_bytes!("../../../engine/crates/poc-client/ui-fonts/orbitron/Orbitron-Bold.ttf").to_vec()));
        let mut load = |name| root.as_ref().and_then(|root| std::fs::read(root.join(name)).ok())
            .map(|bytes| fonts.add(Font::from_bytes(bytes))).unwrap_or_else(|| display.clone());
        let body=load("segoeui.ttf");
        let title=load("segoeuib.ttf");
        Self { body, title, display }
    }

    fn face(&self, size: f32, bold: bool) -> TextFont {
        let face = if bold && size >= 19. { &self.display } else if bold { &self.title } else { &self.body };
        TextFont::from_font_size(size).with_font(face.clone())
    }
}

fn text<'a>(parent: &'a mut ChildSpawnerCommands, fonts: &Fonts, value: &str, size: f32,
    weight: bool, color: Color) -> EntityCommands<'a> {
    parent.spawn((Text::new(value), fonts.face(size, weight), TextColor(color)))
}

fn field(parent: &mut ChildSpawnerCommands, fonts: &Fonts, label: Label, size: f32,
    bold: bool, color: Color) {
    text(parent, fonts, "", size, bold, color).insert(label);
}

fn column(gap: f32) -> Node {
    Node { flex_direction: FlexDirection::Column, row_gap: px(gap), ..default() }
}

fn frame(node: Node) -> (Node, BackgroundColor, BorderColor, RelativeCursorPosition) {
    (node, BackgroundColor(PANEL), BorderColor::all(FRAME), RelativeCursorPosition::default())
}

fn divider(parent: &mut ChildSpawnerCommands) {
    parent.spawn((Node { height: px(1), width: percent(100.), flex_shrink: 0., ..default() },
        BackgroundColor(RULE)));
}

fn header(parent: &mut ChildSpawnerCommands, fonts: &Fonts, name: &str) {
    parent.spawn((Text::new(name), TextFont::from_font_size(11.).with_font(fonts.display.clone()),TextColor(GOLD)));
}

fn button(parent: &mut ChildSpawnerCommands, fonts: &Fonts, action: ButtonAction, title: &str,
    sub: Option<String>, style: Style) {
    let (background, border) = button_colors(style, Interaction::None, false);
    parent.spawn((
        Button, action, style,
        Node {
            min_height: px(if sub.is_some() { 44 } else { 36 }),
            padding: UiRect::axes(px(10), px(5)),
            border: UiRect::all(px(1)), border_radius: BorderRadius::all(px(4)),
            flex_direction: FlexDirection::Column, justify_content: JustifyContent::Center,
            flex_shrink: 0., ..default()
        },
        BackgroundColor(background), BorderColor::all(border),
    )).with_children(|parent| {
        if let ButtonAction::Catalog(Control::Select(slot)) = action {
            parent.spawn((super::thumbnail::Card(slot),ImageNode::default(),Node {
                display: Display::None,width:px(118),height:px(66),align_self:AlignSelf::Center,margin:UiRect::bottom(px(4)),..default()
            }));
        }
        let mut title = text(parent, fonts, title, 13.5, true, IVORY);
        match action {
            ButtonAction::Catalog(Control::Toggle) => { title.insert(Label::CatalogToggle); }
            ButtonAction::Catalog(Control::Select(i)) => { title.insert(Label::CatalogRow(i)); }
            ButtonAction::MapZoom=>{title.insert(Label::MapZoom);}
            ButtonAction::FoundSite=>{title.insert(Label::FoundSite);}
            ButtonAction::Auto => { title.insert(Label::Auto); }
            ButtonAction::ToggleClipping => { title.insert(Label::Clipping); }
            ButtonAction::ToggleZoneBrush => { title.insert(Label::ZoneMode); }
            ButtonAction::Challenge(tier) => { title.insert(Label::Challenge(tier)); }
            ButtonAction::RankScope => { title.insert(Label::RankScope); }
            ButtonAction::Open(index) => { title.insert(Label::City(index)); }
            _ => (),
        }
        if let Some(sub) = sub {
            let color = match style { Style::Tool(accent) => accent, _ => MUTED };
            text(parent, fonts, &sub, 11.5, false, color);
        }
    });
}

fn grid(parent: &mut ChildSpawnerCommands, build: impl FnOnce(&mut ChildSpawnerCommands)) {
    parent.spawn(Node {
        display: Display::Grid, flex_shrink: 0., grid_template_columns: RepeatedGridTrack::minmax(
            2, MinTrackSizingFunction::Px(0.), MaxTrackSizingFunction::Fraction(1.)),
        column_gap: px(6), row_gap: px(6), ..default()
    }).with_children(build);
}

pub(super) fn spawn(commands: &mut Commands, assets: &mut Assets<Font>) {
    let fonts = Fonts::load(assets);
    let f = &fonts;
    commands.spawn((RotationHint, Text::new("Q / E   Rotate"), f.face(14.,true),TextColor(IVORY),
        BackgroundColor(PANEL),BorderColor::all(GOLD),ZIndex(20),
        Node {display:Display::None,position_type:PositionType::Absolute,padding:UiRect::axes(px(10),px(5)),
            border:UiRect::all(px(1)),border_radius:BorderRadius::all(px(4)),..default()}));
    commands.spawn(frame(Node {
        position_type: PositionType::Absolute, left: px(18), right: px(18), top: px(16),
        min_height: px(70), padding: UiRect::axes(px(16), px(9)), align_items: AlignItems::Center,
        column_gap: px(12), border: UiRect { top: px(2), bottom: px(1), ..UiRect::all(px(1)) },
        border_radius: BorderRadius::all(px(5)), ..default()
    })).with_children(|top| {
        top.spawn(Node { width: px(197), min_width: px(138), ..column(2.) }).with_children(|brand| {
            header(brand, f, "GALAXIES REBORN");
            field(brand, f, Label::Title, 21., true, IVORY);
        });
        top.spawn((Section::Board, Node { flex_grow: 1., flex_wrap: FlexWrap::Wrap,
            column_gap: px(8), row_gap: px(4), ..default() })).with_children(|stats| {
            for (name, stat) in [
                ("Day", Stat::Day), ("Treasury", Stat::Treasury), ("Residents", Stat::Residents),
                ("Jobs", Stat::Jobs), ("Water", Stat::Water), ("Power", Stat::Power),
                ("Cargo", Stat::Cargo), ("Militia", Stat::Militia),
            ] {
                stats.spawn(Node { flex_grow: 1., min_width: px(50), padding: UiRect::left(px(9)),
                    border: UiRect::left(px(1)), ..column(2.) })
                    .insert(BorderColor::all(RULE)).with_children(|stat_box| {
                        text(stat_box, f, name, 11.5, false, MUTED);
                        field(stat_box, f, Label::Metric(stat), 19., true,
                            if matches!(stat, Stat::Treasury) { GOLD } else { IVORY });
                    });
            }
        });
        top.spawn(Node { min_width: px(68), margin: UiRect::left(Val::Auto), ..column(2.) })
            .with_children(|badge| {
                field(badge, f, Label::Role, 12.5, true, GOLD);
                field(badge, f, Label::Connection, 11.5, false, CYAN);
            });
    });

    commands.spawn((Section::Lobby, ScrollPanel, frame(Node {
        position_type: PositionType::Absolute, left: px(18), top: px(102), bottom: px(84), width: px(315),
        padding: UiRect::all(px(14)), overflow: Overflow::scroll_y(), border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(5)), ..column(8.)
    }))).with_children(|panel| {
        header(panel,f,"CITY PLANNER");
        button(panel,f,ButtonAction::SiteMenu,"Plan a player city",None,Style::Primary);
        button(panel,f,ButtonAction::Rimward,"Play Rimward Crossing",None,Style::Tool(GOLD));
        button(panel,f,ButtonAction::ImportCharter,"Import charter from copied path",None,Style::Secondary);
        divider(panel);
        field(panel, f, Label::Defaults, 13., false, MUTED);
        button(panel, f, ButtonAction::Create, "Found settlement", None, Style::Primary);
        button(panel, f, ButtonAction::Challenges, "Challenges", None, Style::Tool(GOLD));
        button(panel, f, ButtonAction::Copy, "Copy builder identity", None, Style::Secondary);
        divider(panel);
        for index in 0..16 {
            button(panel, f, ButtonAction::Open(index), "", None, Style::Secondary);
        }
    });

    commands.spawn((Section::Site, ScrollPanel, frame(Node{
        position_type:PositionType::Absolute,left:px(350),top:px(102),bottom:px(84),width:px(455),
        overflow:Overflow::scroll_y(),padding:UiRect::all(px(14)),..column(7.)
    }))).with_children(|p|{
        text(p,f,"Select a city hall site",22.,true,IVORY);
        grid(p,|r|{for (i,n) in ["Tatooine","Naboo","Corellia"].iter().enumerate(){button(r,f,ButtonAction::Planet(i),n,None,Style::Tool(CYAN));}});
        p.spawn((super::planner::Map,RelativeCursorPosition::default(),ImageNode::default(),Node{overflow:Overflow::clip(),width:px(330),height:px(330),min_height:px(330),..default()})).with_children(|map|{
            map.spawn((super::planner::Pin,Node{position_type:PositionType::Absolute,display:Display::None,border:UiRect::all(px(1.5)),border_radius:BorderRadius::all(percent(50)),..default()},ZIndex(2),BorderColor::all(IVORY),BackgroundColor(Color::srgba(0.85,0.95,1.,0.18))));
        });
        p.spawn(Node{column_gap:px(15),..default()}).with_children(|row|{
            text(row,f,"●  NPC city",13.,true,GOLD);
            text(row,f,"■  Player city",13.,true,CYAN);
            text(row,f,"○  Charter boundary",13.,true,IVORY);
        });
        field(p,f,Label::Site,14.,false,IVORY);
        grid(p,|r|{for (i,(name,_)) in city_planner_rules::frontier_city::planner::TIERS.iter().enumerate(){button(r,f,ButtonAction::Rank(i),name,None,Style::Tool(GOLD));}});
        grid(p,|r|{button(r,f,ButtonAction::MapZoom,"Inspect site  ·  4×",None,Style::Secondary);button(r,f,ButtonAction::FoundSite,"Found player city",None,Style::Primary);});
    });
    commands.spawn((Section::Challenges, ScrollPanel, frame(Node {
        position_type: PositionType::Absolute, left: px(352), right: px(18), top: px(102),
        max_width: px(594), max_height: percent(77.), padding: UiRect::all(px(15)), overflow: Overflow::scroll_y(),
        border: UiRect::all(px(1)), border_radius: BorderRadius::all(px(5)), ..column(10.)
    }))).with_children(|panel| {
        text(panel, f, "Municipal challenges", 22., true, IVORY);
        for tier in Tier::ALL {
            button(panel, f, ButtonAction::Challenge(tier), "", None, Style::Tool(GOLD));
        }
        divider(panel);
        text(panel, f, "Leaderboard", 19., true, IVORY);
        panel.spawn(Node { column_gap: px(6), flex_wrap: FlexWrap::Wrap, row_gap: px(6), ..default() })
            .with_children(|tabs| {
                for (tier, name) in [(Tier::Bronze, "Bronze standings"), (Tier::Silver, "Silver standings"), (Tier::Gold, "Gold standings")] {
                    button(tabs, f, ButtonAction::RankTier(tier), name, None, Style::Tool(GOLD));
                }
            });
        grid(panel, |actions| {
            button(actions, f, ButtonAction::RankScope, "Practice board", None, Style::Secondary);
            button(actions, f, ButtonAction::RefreshStandings, "Refresh standings", None, Style::Secondary);
        });
        field(panel, f, Label::RankIdentity, 12.5, false, MUTED);
        field(panel, f, Label::Standings, 14., false, IVORY);
    });

    commands.spawn((Section::Charter, ScrollPanel, frame(Node {
        position_type: PositionType::Absolute, left: px(18), top: px(102), width: px(244),
        max_height: percent(72.), overflow: Overflow::scroll_y(), padding: UiRect::all(px(12)), ..column(8.)
    }))).with_children(|panel| {
        text(panel, f, "Player city", 22., true, IVORY);
        button(panel,f,ButtonAction::Catalog(Control::Toggle),"Structure library",None,Style::Primary);
        button(panel,f,ButtonAction::Use(Tool::Move),"Move structure",None,Style::Secondary);
        button(panel,f,ButtonAction::Use(Tool::Clear),"Remove structure",None,Style::Secondary);
        text(panel,f,"Q / E rotate   ·   Click to place",13.,false,GOLD);
        button(panel,f,ButtonAction::Boundary,"Show tier boundary",None,Style::Tool(CYAN));
        button(panel,f,ButtonAction::Walk,"Walk city",None,Style::Secondary);
        button(panel,f,ButtonAction::ExportCharter,"Export city charter",None,Style::Secondary);
        button(panel,f,ButtonAction::SaveScene(super::visit::Kind::Player),"Save player city",None,Style::Secondary);
        button(panel,f,ButtonAction::Cities,"Return to menu",None,Style::Secondary);
    });

    commands.spawn((Section::Board, ScrollPanel, frame(Node {
        position_type: PositionType::Absolute, left: px(18), top: px(102), bottom: px(84), width: px(248),
        padding: UiRect::all(px(12)), overflow: Overflow::scroll_y(), border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(5)), ..column(8.)
    }))).with_children(|panel| {
        text(panel, f, "Construction", 21., true, IVORY);
        button(panel, f, ButtonAction::Catalog(Control::Toggle), "Planet buildings", None, Style::Primary);
        grid(panel, |tools| {
            button(tools, f, ButtonAction::Use(Tool::Road), "Straight road", None, Style::Tool(GOLD));
            button(tools, f, ButtonAction::Use(Tool::Curve), "Curved road", None, Style::Tool(GOLD));
            button(tools, f, ButtonAction::Use(Tool::Move), "Move / Bend", None, Style::Tool(CYAN));
            button(tools, f, ButtonAction::Use(Tool::Clear), "Clear", None, Style::Tool(MUTED));
        });
        divider(panel);
        header(panel, f, "LAND USE");
        grid(panel, |zones| {
            for (zone, name, accent) in [
                (Zone::Residential, "Residential", Color::srgb(0.53, 0.85, 0.64)),
                (Zone::Commercial, "Commercial", CYAN),
                (Zone::Industrial, "Industrial", Color::srgb(0.95, 0.68, 0.38)),
            ] {
                button(zones, f, ButtonAction::Use(Tool::Zone(zone)), name, Some("80 credits".into()), Style::Tool(accent));
            }
        });
        divider(panel);
        header(panel, f, "FACILITIES");
        grid(panel, |facilities| {
            for facility in Facility::ALL {
                button(facilities, f, ButtonAction::Use(Tool::Build(facility)), facility.name(),
                    Some(format!("{} credits", facility.cost())), Style::Tool(CYAN));
            }
        });
        divider(panel);
        field(panel, f, Label::Tool, 12.5, false, MUTED);
        panel.spawn((super::thumbnail::Tile, ImageNode::default(), Node {
            display: Display::None, width: percent(100.), aspect_ratio: Some(256. / 144.),
            flex_shrink: 0., border_radius: BorderRadius::all(px(4)), ..default()
        }));
        panel.spawn((super::thumbnail::Pager, Node {
            display: Display::None, align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween, ..default()
        })).with_children(|row| {
            button(row, f, ButtonAction::BrowseStyles(-1), "Prev", None, Style::Secondary);
            text(row, f, "", 12.5, true, MUTED).insert(super::thumbnail::Caption);
            button(row, f, ButtonAction::BrowseStyles(1), "Next", None, Style::Secondary);
        });
    });

    commands.spawn((Section::PlanetCatalog, ScrollPanel, frame(Node {
        position_type: PositionType::Absolute, left: px(278), top: px(102), width: px(475),
        max_width: percent(52.), bottom:px(84), overflow: Overflow::scroll_y(), padding:UiRect::all(px(16)),
        border_radius:BorderRadius::all(px(8)),border: UiRect::all(px(1)), ..column(8.)
    }), ZIndex(4))).with_children(|panel| {
        panel.spawn(Node {justify_content:JustifyContent::SpaceBetween,align_items:AlignItems::Center,..default()}).with_children(|row| {
            text(row,f,"Building library",23.,true,IVORY);
            button(row,f,ButtonAction::Catalog(Control::Close),"Close",None,Style::Secondary);
        });
        panel.spawn((Section::Inspection,column(4.))).with_children(|view| {
            field(view,f,Label::Inspection,14.,true,GOLD);
            view.spawn((super::thumbnail::Inspection,ImageNode::default(),Node {width:px(192),height:px(108),align_self:AlignSelf::Center,..default()}));
            grid(view,|r|{
                button(r,f,ButtonAction::Catalog(Control::Turn(-15)),"Turn left",None,Style::Secondary);
                button(r,f,ButtonAction::Catalog(Control::Turn(15)),"Turn right",None,Style::Secondary);
            });
            button(view,f,ButtonAction::Catalog(Control::Place),"Place building",None,Style::Primary);
        });
        panel.spawn(Node {column_gap:px(6),flex_wrap:FlexWrap::Wrap,..default()}).with_children(|tabs| {
            for (collection,label) in [("Featured buildings","Featured"),("Mos Eisley · Tatooine","Mos Eisley"),("Bestine · Tatooine","Bestine")] {
                button(tabs,f,ButtonAction::Catalog(Control::Collection(collection)),label,None,Style::Tool(GOLD));
            }
        });
        panel.spawn((Node {min_height:px(40),padding:UiRect::axes(px(12),px(7)),
            border:UiRect::left(px(3)),align_items:AlignItems::Center,..default()},
            BackgroundColor(Color::srgb(0.14,0.102,0.055)),BorderColor::all(CYAN))).with_children(|row| {
            field(row,f,Label::CatalogSearch,15.,false,IVORY);
        });
        field(panel,f,Label::CatalogGroup,14.,true,GOLD);
        grid(panel, |cards| {
            for slot in 0..PAGE {
                button(cards,f,ButtonAction::Catalog(Control::Select(slot)),"Loading",None,Style::Tool(CYAN));
            }
        });
        grid(panel,|r| {
            button(r,f,ButtonAction::Catalog(Control::Page(-1)),"Previous page",None,Style::Secondary);
            button(r,f,ButtonAction::Catalog(Control::Page(1)),"Next page",None,Style::Secondary);
        });
        divider(panel);
        grid(panel,|r| {
            button(r,f,ButtonAction::Catalog(Control::Group(-1)),"Previous collection",None,Style::Secondary);
            button(r,f,ButtonAction::Catalog(Control::Group(1)),"Next collection",None,Style::Secondary);
        });
        button(panel,f,ButtonAction::Catalog(Control::ClearSearch),"Clear search",None,Style::Secondary);
        button(panel,f,ButtonAction::Catalog(Control::Automatic),"Use automatic appearance",None,Style::Secondary);
    });

    commands.spawn((Section::Board, ScrollPanel, frame(Node {
        position_type: PositionType::Absolute, right: px(18), top: px(102), width: px(222),
        max_height: percent(72.), overflow: Overflow::scroll_y(),
        padding: UiRect::all(px(11)), border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(5)), ..column(6.)
    }))).with_children(|panel| {
        button(panel,f,ButtonAction::Boundary,"Toggle tier boundary",None,Style::Tool(CYAN));
        button(panel,f,ButtonAction::ExportCharter,"Export city charter",None,Style::Secondary);
        header(panel, f, "ACTIVE TOOL");
        field(panel,f,Label::ActiveTool,19.,true,IVORY);
        panel.spawn((Section::ChallengeRun, column(5.))).with_children(|challenge| {
            field(challenge, f, Label::Run, 16., true, GOLD);
            field(challenge, f, Label::RunGoal, 12.5, false, IVORY);
            button(challenge, f, ButtonAction::PublishChallenge, "Publish Discord score", None, Style::Primary);
            for (tier, label) in [(Tier::Bronze, "New Bronze attempt"), (Tier::Silver, "New Silver attempt"), (Tier::Gold, "New Gold attempt")] {
                button(challenge, f, ButtonAction::Restart(tier), label, None, Style::Secondary);
            }
            button(challenge, f, ButtonAction::Challenges, "Challenge standings", None, Style::Secondary);
            divider(challenge);
        });
        panel.spawn((Section::Rotation,column(5.))).with_children(|group| {
        field(group, f, Label::Heading, 13., false, MUTED);
        grid(group, |rotation| {
            button(rotation, f, ButtonAction::Rotate(-5), "Rotate left", None, Style::Secondary);
            button(rotation, f, ButtonAction::Rotate(5), "Rotate right", None, Style::Secondary);
        });
        });
        button(panel, f, ButtonAction::ToggleClipping, "Clipping off", None, Style::Tool(GOLD));
        panel.spawn((Section::Zoning, column(5.))).with_children(|zoning| {
            button(zoning, f, ButtonAction::ToggleZoneBrush, "Circular brush", None, Style::Secondary);
            zoning.spawn((Section::BrushOptions, column(4.))).with_children(|brush| {
                field(brush, f, Label::BrushRadius, 12., true, IVORY);
                grid(brush, |sizing| {
                    button(sizing, f, ButtonAction::BrushRadius(-12), "Smaller", None, Style::Secondary);
                    button(sizing, f, ButtonAction::BrushRadius(12), "Larger", None, Style::Secondary);
                });
            });
        });
        divider(panel);
        header(panel, f, "REGIONAL TRADE");
        grid(panel, |trade| {
            button(trade, f, ButtonAction::Export, "Export", Some("+125".into()), Style::Secondary);
            button(trade, f, ButtonAction::Import, "Import", Some("-180".into()), Style::Secondary);
        });
        divider(panel);
        button(panel, f, ButtonAction::ToggleMultiplayerTools, "Co-op tools", None, Style::Secondary);
        panel.spawn((Section::Multiplayer, column(6.))).with_children(|panel| {
            header(panel, f, "CO-OP CAREER");
            panel.spawn((Section::ChooseCareer, column(5.))).with_children(|choose| {
                for career in Career::ALL {
                    button(choose, f, ButtonAction::Career(career), career.name(), None, Style::Secondary);
                }
            });
            panel.spawn((Section::ActiveCareer, column(4.))).with_children(|career| {
                field(career, f, Label::Career, 13.5, true, CYAN);
                field(career, f, Label::Assignment, 12.5, true, IVORY);
                field(career, f, Label::CareerStep, 12., false, MUTED);
            });
            field(panel, f, Label::Charter, 11.5, false, GOLD);
            panel.spawn((Section::Owner, column(6.))).with_children(|owner| {
                divider(owner);
                header(owner, f, "CITY ACCESS");
                grid(owner, |access| {
                    button(access, f, ButtonAction::Invite, "Invite", None, Style::Secondary);
                    button(access, f, ButtonAction::Revoke, "Revoke", None, Style::Secondary);
                });
                text(owner, f, "Uses the builder ID on your clipboard", 11.5, false, MUTED);
            });
        });
        button(panel,f,ButtonAction::Walk,"Walk city",None,Style::Tool(GOLD));
        grid(panel,|r|{
            button(r,f,ButtonAction::SaveScene(super::visit::Kind::Player),"Save player city",None,Style::Secondary);
            button(r,f,ButtonAction::SaveScene(super::visit::Kind::Npc),"Save NPC city",None,Style::Secondary);
        });
        button(panel, f, ButtonAction::Cities, "Saved settlements", None, Style::Secondary);
        divider(panel);
        header(panel, f, "LANDSCAPING");
        grid(panel, |tools| {
            for tool in city_planner_rules::frontier_city::LandscapeTool::ALL {
                button(tools, f, ButtonAction::Use(Tool::Landscape(tool)), tool.name(), None, Style::Tool(CYAN));
            }
        });
    });

    commands.spawn(frame(Node {
        position_type: PositionType::Absolute, left: px(18), right: px(18), bottom: px(16),
        min_height: px(54), column_gap: px(10), padding: UiRect::axes(px(12), px(6)),
        align_items: AlignItems::Center, border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(5)), ..default()
    })).with_children(|dock| {
        dock.spawn(Node { flex_grow: 1., ..column(2.) }).with_children(|event| {
            field(event, f, Label::Notice, 12.5, true, GOLD);
            field(event, f, Label::Bulletin, 13., false, IVORY);
        });
        dock.spawn((Section::Walk,Node{align_items:AlignItems::Center,column_gap:px(8),..default()})).with_children(|r|{
            text(r,f,"WASD move  /  Arrows look  /  Shift run",13.,true,GOLD);
            button(r,f,ButtonAction::Walk,"Return to survey",None,Style::Secondary);
        });
        dock.spawn((Section::Board, Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }))
            .with_children(|controls| {
                text(controls, f, "WASD Pan  /  Wheel Zoom  /  Q E Rotate", 11.5, false, MUTED);
                button(controls, f, ButtonAction::CancelDraft, "Cancel draft", None, Style::Secondary);
                button(controls, f, ButtonAction::Auto, "Run", None, Style::Secondary);
                button(controls, f, ButtonAction::Advance, "Next day", None, Style::Primary);
            });
    });
}

fn button_colors(style: Style, interaction: Interaction, selected: bool) -> (Color, Color) {
    match (style, interaction, selected) {
        (Style::Tool(accent), _, true) => (Color::srgb(0.25, 0.185, 0.085), accent),
        (_, Interaction::Pressed, _) => (Color::srgb(0.31, 0.25, 0.15), GOLD),
        (Style::Primary, Interaction::Hovered, _) => (Color::srgb(0.34, 0.26, 0.12), GOLD),
        (Style::Primary, _, _) => (Color::srgb(0.26, 0.20, 0.11), Color::srgb(0.58, 0.45, 0.24)),
        (_, Interaction::Hovered, _) => (Color::srgb(0.215, 0.165, 0.095), CYAN),
        _ => (Color::srgb(0.141, 0.102, 0.055), RULE),
    }
}

fn career_step(progress: &Progress, city: &City) -> String {
    if progress.complete { return "Assignment complete".into(); }
    match progress.career {
        Career::TransitTrade if !progress.commissioned => "Build a connected trade depot and supply power.".into(),
        Career::TransitTrade if !progress.anchorhead_import => "Import 5 cargo from Anchorhead.".into(),
        Career::TransitTrade => "Export 5 cargo to Mos Eisley.".into(),
        Career::HousingPlanning if progress.site.is_none() => "Place a residential district.".into(),
        Career::HousingPlanning if !progress.commissioned => "Develop your district with road access, water and power.".into(),
        Career::HousingPlanning => format!("Keep your district served and the city at {HOUSING_RESIDENTS} residents. {}/{HOUSING_DAYS} days.",
            progress.housing_days),
        Career::UtilitiesIndustry if progress.site.is_none() || progress.details.power_project.is_none() =>
            "Build a moisture farm and power station with regional road access.".into(),
        Career::UtilitiesIndustry => {
            let cargo = if progress.details.shipment { "Factory shipment logged." }
                else { "Place an industrial district and produce cargo there." };
            format!("Keep water and power above demand. {}/{UTILITY_DAYS} days. {cargo}", progress.details.service_days)
        }
        Career::CivicServices if progress.site.is_none() =>
            "Build a medical center near two residential districts.".into(),
        Career::CivicServices => format!(
            "Serve two developed districts within {CIVIC_RADIUS:.0} m. {}/{CIVIC_NEIGHBORHOODS} districts, {}/{CIVIC_DAYS} days.",
            progress.details.neighborhoods, progress.details.service_days),
        Career::MilitiaEmergency if !progress.commissioned =>
            "Build a connected militia post in a populated city.".into(),
        Career::MilitiaEmergency => match city.settings.threat.raid_interval() {
            Some(interval) => format!("Repel a creature wave with your post connected. Next wave in {} days.",
                interval - city.day % interval),
            None => format!("Keep your post connected and staffed for a readiness drill. {}/{DRILL_DAYS} days.",
                progress.details.service_days),
        },
    }
}

#[derive(Component)]
struct RotationHint;
fn rotation_hint(
    survey: Res<super::Survey>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut hints: Query<(&mut Node, &mut Text), With<RotationHint>>,
) {
    let Ok((mut node, mut label)) = hints.single_mut() else {
        return;
    };
    let preview = survey.cursor.as_ref().and_then(|(cursor, _, proposal)| {
        if let super::art::Preview::Building(_, pose) = proposal.preview
            && (matches!(cursor.tool, Tool::Zone(_) | Tool::Build(_))
                || matches!(cursor.draft, super::Draft::Building(_)))
        {
            Some(pose.heading)
        } else {
            None
        }
    });
    if let Some(angle) = preview
        && let Ok(window) = windows.single()
        && let Some(at) = window.cursor_position()
    {
        node.display = Display::Flex;
        node.left = px((at.x + 18.).min((window.width() - 175.).max(0.)));
        node.top = px((at.y + 22.).min((window.height() - 40.).max(0.)));
        let message = format!("Q / E   Rotate   {:.0}°", angle.rem_euclid(360.));
        if label.0 != message {
            label.0 = message;
        }
    } else {
        node.display = Display::None;
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(Update,rotation_hint.after(super::survey_input));
    app.add_systems(Update, update.after(super::survey_input));
}

fn update(
    state: Res<Session>, load: Res<ArtLoad>, library: Option<Res<Library>>,
    mut labels: Query<(&Label, &mut Text, &mut Node), (Without<Section>, Without<ButtonAction>)>,
    mut sections: Query<(&Section, &mut Node), Without<ButtonAction>>,
    mut buttons: Query<(&ButtonAction, &Interaction, &Style, &mut Node, &mut BackgroundColor, &mut BorderColor)>,
) {
    let row = state.active();
    let career = row.and_then(|row| row.career.as_ref());
    let run = row.and_then(|row| row.city.challenge.as_ref());
    for (action, interaction, style, mut node, mut bg, mut border) in &mut buttons {
        let active = matches!(action,ButtonAction::Planet(i) if *i==state.planner.planet) || matches!(action,ButtonAction::Rank(i) if *i==state.planner.rank) || matches!(action,ButtonAction::Boundary) && state.planner.barrier || matches!(action, ButtonAction::Use(tool) if *tool == state.tool)
            || matches!(action, ButtonAction::Catalog(Control::Collection(name)) if library.as_ref().is_some_and(|lib|lib.selected_collection(&state.picker,name)))
            || matches!(action, ButtonAction::ToggleClipping) && state.clipping
            || matches!(action, ButtonAction::RankTier(tier) if *tier == state.rank_tier);
        let (background, outline) = button_colors(*style, *interaction, active);
        if bg.0 != background { bg.0 = background; }
        if border.top != outline { *border = BorderColor::all(outline); }
        let visible = match *action {
            ButtonAction::Catalog(Control::Collection(_) | Control::Group(_) | Control::Automatic) if row.is_some_and(|r| r.city.site.is_some()) => Some(false),
            ButtonAction::Boundary | ButtonAction::ExportCharter =>Some(row.is_some_and(|r|r.city.site.is_some())),
            ButtonAction::Walk => Some(state.imported.is_none()),
            ButtonAction::Catalog(Control::Collection(name)) => Some(library.as_ref().is_some_and(|lib|lib.collection(name).is_some())),
            ButtonAction::Catalog(Control::ClearSearch) => Some(!state.picker.query.is_empty()),
            ButtonAction::Catalog(Control::Page(_)) => Some(library.as_ref().is_some_and(|lib|lib.has_pages(&state.picker))),
            ButtonAction::Catalog(Control::Select(i)) => Some(library.as_ref().is_some_and(|lib|lib.entry(&state.picker,i).is_some())),
            ButtonAction::Open(index) => Some(state.sandbox(index).is_some()),
            ButtonAction::ToggleClipping | ButtonAction::ToggleMultiplayerTools => Some(run.is_none()),
            ButtonAction::Restart(tier) => Some(run.is_some_and(|run| run.tier == tier && run.result.is_some())),
            ButtonAction::PublishChallenge => Some(run.and_then(|run| run.result).is_some_and(|result| result.qualified)),
            ButtonAction::Advance | ButtonAction::Auto => Some(run.is_none_or(|run| run.result.is_none())),
            _ => None,
        };
        if let Some(visible) = visible {
            let display = if visible { Display::Flex } else { Display::None };
            if node.display != display { node.display = display; }
        }
    }
    if !(state.is_changed() || load.is_changed() || library.as_ref().is_some_and(|lib|lib.is_changed())) { return; }
    for (section, mut node) in &mut sections {
        let visible = match section {
            Section::Inspection => state.picker.inspect.is_some(),
            Section::Walk => state.walking,
            Section::Rotation => matches!(state.tool,Tool::Build(_) | Tool::Move) || matches!(state.tool,Tool::Zone(_)) && !state.zone_brush,
            Section::PlanetCatalog => row.is_some() && state.picker.open,
            Section::Site=>row.is_none() && state.planner.open,
            Section::Lobby => row.is_none(),
            Section::Board => row.is_some_and(|r| r.city.site.is_none()) && !state.walking,
            Section::Charter => row.is_some_and(|r| r.city.site.is_some()) && !state.walking,
            Section::Owner => row.is_some_and(|row| row.owner),
            Section::ChooseCareer => row.is_some() && career.is_none(),
            Section::ActiveCareer => career.is_some(),
            Section::Zoning => matches!(state.tool, Tool::Zone(_)),
            Section::BrushOptions => state.zone_brush,
            Section::Multiplayer => run.is_none() && state.multiplayer_tools,
            Section::Challenges => row.is_none() && state.show_challenges,
            Section::ChallengeRun => run.is_some(),
        };
        let display = if visible { Display::Flex } else { Display::None };
        if node.display != display { node.display = display; }
    }
    for (label, mut text, mut node) in &mut labels {
        let value = match label {
            Label::Inspection if row.is_some_and(|r| r.city.site.is_some()) => state.picker.inspect.and_then(|(id, angle)| {
                let s = city_planner_rules::frontier_city::planner::structure(id)?;
                let skill = if s.ability.is_empty() { String::new() } else { format!("  ·  {}", s.ability.replace('_', " ")) };
                Some(format!("{}  ·  {} lots  ·  Rank {}  ·  {angle}°{skill}", library.as_ref()?.name(id), s.lots, s.rank.max(1)))
            }).unwrap_or_default(),
            Label::Inspection => state.picker.inspect.and_then(|(id,angle)|library.as_ref().map(|lib|format!("{}  ·  {angle}°",super::catalog::title(&lib.name(id))))).unwrap_or_default(),
            Label::CatalogSearch => if state.picker.query.is_empty() {"Search by building, planet or city…".into()} else {format!("Search   {}",state.picker.query)},
            Label::CatalogToggle if row.is_some_and(|r|r.city.site.is_some()) => "Structure library".into(),
            Label::CatalogToggle => state.picker.selected.and_then(|id| library.as_ref().map(|l|{
                let name=l.name(id); if l.unavailable(id,state.tool){format!("{name} (unavailable)")} else {format!("Appearance · {name}")}
            })).unwrap_or_else(||"Planet buildings".into()),
            Label::CatalogGroup => library.as_ref().map_or_else(||"Loading retail archive".into(),|l|l.heading(&state.picker)),
            Label::CatalogRow(i) => library.as_ref().and_then(|l|l.entry(&state.picker,*i).map(|id|super::catalog::title(&l.name(id)))).unwrap_or_default(),
            Label::Bulletin if row.is_some_and(|r|r.city.site.is_some()) && !state.walking=>"WASD pan   ·   Wheel zoom   ·   J / L orbit   ·   I / K tilt".into(),
            Label::MapZoom=>if state.planner.zoom_centre.is_some(){"Show whole planet".into()}else{"Inspect site  ·  4×".into()},
            Label::FoundSite=>if state.planner.importing(){"Restore player city".into()}else{"Found player city".into()},
            Label::Site if state.planner.open=>state.planner.caption(),
            Label::Site=>String::new(),
            Label::Title => row.map_or("City Planner", |row| &row.city.settings.name).to_owned(),
            Label::Role if state.imported.is_some()=>state.imported.unwrap().label().into(),
            Label::Role => row.map_or("", |row| if row.owner { "Mayor" } else { "Builder" }).into(),
            Label::Connection if state.imported.is_some()=>"Saved scene".into(),
            Label::Connection => if !state.connected { "Disconnected".into() }
                else if state.realm.local() { "Local realm".into() } else { "Shared realm".into() },
            Label::Bulletin | Label::Notice if state.walking=>String::new(),
            Label::Notice => if !state.notice.is_empty() {
                state.notice.clone()
            } else {
                load.status.as_deref().filter(|value| *value != "Retail catalog ready.")
                    .unwrap_or(if load.status.is_none() { "Loading stock terrain and buildings..." } else { "" }).into()
            },
            Label::Bulletin => row.map_or_else(String::new, |row| {
                let city = &row.city;
                let pending = city.plan.buildings.iter().any(|building| building.tier == 0
                    && matches!(building.kind, BuildingKind::District(_)));
                if pending && city.census.water == 0 && city.census.power == 0 {
                    "Connect a moisture farm and power station to grow your districts.".into()
                } else if pending && city.census.water.min(city.census.power) <= city.census.utility_demand {
                    "Expand water or power capacity to develop more districts.".into()
                } else {
                    city.bulletin.replace(" · ", "  |  ")
                }
            }),
            Label::Tool => if state.guidance.is_empty() && state.zone_brush && matches!(state.tool, Tool::Zone(_)) {
                "Paint along roads. Drag to extend the district.".into()
            } else if state.guidance.is_empty() { state.draft.hint(state.tool).into() }
                else { state.guidance.clone() },
            Label::ActiveTool => match state.tool {
                Tool::Road=>"Straight road", Tool::Curve=>"Curved road", Tool::Clear=>"Demolish", Tool::Move=>"Move or bend",
                Tool::Zone(Zone::Residential)=>"Residential", Tool::Zone(Zone::Commercial)=>"Commercial",Tool::Zone(Zone::Industrial)=>"Industrial",
                Tool::Build(f)=>f.name(),Tool::Landscape(t)=>t.name(),
            }.into(),
            Label::Heading => format!("Orientation   {:.0}°", state.heading),
            Label::Clipping => if state.clipping { "Clipping on".into() } else { "Clipping off".into() },
            Label::ZoneMode => if state.zone_brush { "Circular brush".into() } else { "Single district".into() },
            Label::BrushRadius => format!("Brush radius {:.0} m", state.brush_radius),
            Label::Challenge(tier) => {
                let rules = tier.rules();
                let detail = state.challenge(*tier).map_or_else(|| format!("{} days · {} residents", rules.days, rules.residents), |row| {
                    let challenge = row.city.challenge.as_ref().unwrap();
                    challenge.result.map_or_else(|| format!("Resume day {} of {}", row.city.day, rules.days),
                        |score| format!("View result · {} points", score.points))
                });
                format!("{}  /  {detail}", rules.name)
            }
            Label::RankScope => if state.rank_discord { "Discord board".into() } else { "Practice board".into() },
            Label::RankIdentity => state.discord_name.as_ref().map_or_else(
                || "Sign in with Discord in the launcher to publish a result.".into(),
                |name| format!("Discord · {name}")),
            Label::Standings => {
                let mut entries: Vec<_> = state.standings.iter()
                    .filter(|entry| entry.tier == state.rank_tier.code() && entry.discord == state.rank_discord).collect();
                entries.sort_by_key(|entry| entry.place);
                if entries.is_empty() { "No qualifying scores yet.".into() } else {
                    entries.into_iter().map(|entry| format!("{:>2}.  {}   /   {} points  ·  {} residents",
                        entry.place, entry.display, entry.points, entry.residents))
                        .collect::<Vec<_>>().join("\n")
                }
            }
            Label::Run => run.zip(row).map_or_else(String::new, |(run, row)| {
                let score = run.result.unwrap_or_else(|| run.score(&row.city));
                format!("{} points", score.points)
            }),
            Label::RunGoal => run.zip(row).map_or_else(String::new, |(run, row)| {
                let rules = run.tier.rules();
                if let Some(score) = run.result {
                    if score.qualified { "Challenge qualified. Your practice result is saved.".into() }
                    else { "Challenge ended before the qualification goals were met.".into() }
                } else {
                    format!("Day {} of {} · {} / {} residents\nFinish with funded, serviced districts.",
                        row.city.day, rules.days, row.city.census.population, rules.residents)
                }
            }),
            Label::Career => career.map_or_else(String::new, |progress| format!("{}  /  {} XP", progress.career.name(), progress.xp())),
            Label::Assignment => career.map_or("", |progress| progress.career.assignment()).into(),
            Label::CareerStep => career.zip(row).map_or_else(String::new, |(progress, row)| career_step(progress, &row.city)),
            Label::Charter => if row.is_some_and(|row| row.city.first_charter) { "First Charter earned".into() }
                else { "First Charter  /  Transit and Housing unlock it together".into() },
            Label::Auto => if state.auto { "Pause".into() } else { "Run".into() },
            Label::Defaults => format!("{}\n{:.2} km across / {:?} threats", state.defaults.name,
                f32::from(state.defaults.width) * city_planner_rules::frontier_city::LOT_METRES / 1000., state.defaults.threat),
            Label::City(index) => state.sandbox(*index).map_or(String::new(), |row| {
                if let Some(site) = &row.city.site { return format!("{} / {} / {}", row.city.settings.name, site.planet, city_planner_rules::frontier_city::planner::TIERS[site.tier as usize - 1].0); }
                format!("{} / Day {}{}", row.city.settings.name, row.city.day, if row.owner { "" } else { " / Shared" })
            }),
            Label::Metric(stat) => row.map_or(String::new(), |row| {
                let city = &row.city;
                let c = &city.census;
                match stat {
                    Stat::Day => city.day.to_string(),
                    Stat::Treasury => city.credits.to_string(),
                    Stat::Residents => format!("{}/{}", c.population, c.housing),
                    Stat::Jobs => c.jobs.to_string(),
                    Stat::Water => format!("{}/{}", c.water, c.utility_demand),
                    Stat::Power => format!("{}/{}", c.power, c.utility_demand),
                    Stat::Cargo => city.cargo.to_string(),
                    Stat::Militia => c.militia.to_string(),
                }
            }),
        };
        if text.0 != value { text.0 = value; }
        if matches!(label, Label::Notice | Label::Bulletin | Label::Role) {
            let display = if text.0.is_empty() { Display::None } else { Display::Flex };
            if node.display != display { node.display = display; }
        }
    }
}
