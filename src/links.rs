//! Display Links: `DisplayLinkBlock`, its block entity and item, and what `AllDisplaySources` and
//! `AllDisplayTargets` read and write. The settings are kept in a block entity of the game's own,
//! under Create's names.
//!
//! Left out: scoreboards of command blocks, which a mod can't read, and the sources whose blocks
//! aren't there yet: cuckoo clocks, seats, elevators, trains, Factory Gauges, computers.
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use mod_api::text::Text;
use mod_api::*;

use crate::belt_hooks::block_string;
use crate::boards::{self, Board, Section, max_chars};
use crate::engine::boiler::MAX_LEVEL;
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::funnel_hooks::{Target as Inventory, dir_to_api};
use crate::funnels::Slots;
use crate::gearshifts::prop;
use crate::observers::{self, Kind, dir, id_of};
use crate::persistence::{child, float, get, int, put, put_float, put_int, put_text, text};
use crate::outliner::{Outline, Shape, Slot};
use crate::redstone::redstone;
use crate::steam_hooks::number;
use crate::stock_hooks::{colored, hand_stack};
use crate::tunnels::add;
use crate::{CreateState, dims, dir_from_api, replace_prop_in_state_str as with, resolve_item_id, state};

pub const ID: &str = "create:display_link";
/// `displayLinkRange`
const RANGE: f64 = 64.0;
/// `FlapDisplaySection.MONOSPACE` and `WIDE_MONOSPACE`
const MONOSPACE: f32 = 7.0;
const WIDE: f32 = 9.0;
const ENTRIES_PER_PAGE: usize = 8;

// ---------------------------------------------------------------------------------------------
// Sources
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    DeathCount,
    EnchantPower,
    RedstonePower,
    NixieTube,
    ItemNames,
    Boiler,
    FillLevel,
    KineticSpeed,
    KineticStress,
    AccumulateItems,
    ItemThroughput,
    CountItems,
    ListItems,
    CountFluids,
    ListFluids,
    PackageAddress,
    TimeOfDay,
    StopWatch,
    EntityName,
    GaugeStatus,
}

/// A list to choose from: what it is kept as, its width, its title and what there is.
pub struct Choice {
    pub key: &'static str,
    pub width: f32,
    pub title: &'static str,
    /// Where the names of its options are.
    pub prefix: &'static str,
    pub options: &'static [&'static str],
}

impl Source {
    /// Its id, and its name's key.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::DeathCount => ("death_count", "player_deaths"),
            Self::EnchantPower => ("enchant_power", "max_enchant_level"),
            Self::RedstonePower => ("redstone_power", "redstone_power"),
            Self::NixieTube => ("nixie_tube", "nixie_tube"),
            Self::ItemNames => ("item_names", "combine_item_names"),
            Self::Boiler => ("boiler", "boiler_status"),
            Self::FillLevel => ("fill_level", "fill_level"),
            Self::KineticSpeed => ("kinetic_speed", "kinetic_speed"),
            Self::KineticStress => ("kinetic_stress", "kinetic_stress"),
            Self::AccumulateItems => ("accumulate_items", "accumulate_items"),
            Self::ItemThroughput => ("item_throughput", "item_throughput"),
            Self::CountItems => ("count_items", "count_items"),
            Self::ListItems => ("list_items", "list_items"),
            Self::CountFluids => ("count_fluids", "fluid_amount"),
            Self::ListFluids => ("list_fluids", "list_fluids"),
            Self::PackageAddress => ("read_package_address", "read_package_address"),
            Self::TimeOfDay => ("time_of_day", "time_of_day"),
            Self::StopWatch => ("stop_watch", "stop_watch"),
            Self::EntityName => ("entity_name", "entity_name"),
            Self::GaugeStatus => ("gauge_status", "gauge_status"),
        }
    }

    pub fn id(self) -> String {
        format!("create:{}", self.names().0)
    }

    pub fn name_key(self) -> String {
        format!("display_source.{}", self.names().1)
    }

    /// `DisplaySource.getAll`
    pub fn all_at(state: &str) -> &'static [Source] {
        match id_of(state) {
            "minecraft:respawn_anchor" => &[Self::DeathCount],
            "minecraft:enchanting_table" => &[Self::EnchantPower],
            "minecraft:target" => &[Self::RedstonePower],
            "create:belt" | "create:depot" | "create:weighted_ejector" => &[Self::ItemNames],
            "create:fluid_tank" => &[Self::Boiler],
            "create:speedometer" => &[Self::KineticSpeed],
            "create:stressometer" => &[Self::KineticStress],
            "create:andesite_tunnel" | "create:brass_tunnel" => &[Self::AccumulateItems, Self::ItemThroughput],
            crate::fixtures::CLOCK => &[Self::TimeOfDay, Self::StopWatch],
            observers::THRESHOLD => &[Self::FillLevel],
            crate::gauge_hooks::ID => &[Self::GaugeStatus],
            observers::SMART => {
                &[Self::CountItems, Self::ListItems, Self::CountFluids, Self::ListFluids, Self::PackageAddress]
            }
            _ if crate::seats::is(state) => &[Self::EntityName],
            _ if crate::nixie::is(state) => &[Self::NixieTube],
            _ => &[],
        }
    }

    /// The one `config` names, if it is still one of the block's.
    pub fn chosen(config: &Compound, state: &str) -> Option<Source> {
        let id = text(config, "Id")?;
        Self::all_at(state).iter().copied().find(|s| s.id() == id)
    }

    /// `instanceof SingleLineDisplaySource`
    pub fn single(self) -> bool {
        !self.is_list() && self != Self::Boiler
    }

    fn is_list(self) -> bool {
        matches!(self, Self::ListItems | Self::ListFluids | Self::DeathCount | Self::GaugeStatus)
    }

    /// `valueFirst`
    fn value_first(self) -> bool {
        matches!(self, Self::ListItems | Self::GaugeStatus)
    }

    /// `allowsLabeling`
    pub fn labels(self, target: Option<Target>) -> bool {
        self.single() && !(self == Self::NixieTube && target == Some(Target::Nixie))
    }

    /// `getPassiveRefreshTicks`
    fn every(self) -> u32 {
        match self {
            Self::AccumulateItems | Self::ItemThroughput => 200,
            Self::StopWatch => 20,
            _ => 100,
        }
    }

    /// The choice in the first or the second row of the window.
    pub fn choice(self, first: bool) -> Option<Choice> {
        let choice = |key, width, title, prefix, options| Some(Choice { key, width, title, prefix, options });
        match (self, first) {
            (Self::ListItems | Self::ListFluids | Self::GaugeStatus, true) => choice(
                "Format",
                75.0,
                "display_source.value_list.display",
                "display_source.value_list",
                &["shortened", "full_number"],
            ),
            (Self::FillLevel, false) => choice(
                "Mode",
                120.0,
                "display_source.fill_level.display",
                "display_source.fill_level",
                &["percent", "progress_bar"],
            ),
            (Self::RedstonePower, false) => choice(
                "Mode",
                120.0,
                "display_source.redstone_power.display",
                "display_source.redstone_power",
                &["number", "progress_bar"],
            ),
            (Self::KineticStress, false) => choice(
                "Mode",
                120.0,
                "display_source.kinetic_stress.display",
                "display_source.kinetic_stress",
                &["progress_bar", "percent", "current", "max", "remaining"],
            ),
            (Self::TimeOfDay, false) => choice(
                "Cycle",
                60.0,
                "display_source.time.format",
                "display_source.time",
                &["12_hour", "24_hour"],
            ),
            (Self::KineticSpeed, false) => choice(
                "Directional",
                95.0,
                "gui.scrollInput.defaultTitle",
                "display_source.kinetic_speed",
                &["absolute", "directional"],
            ),
            (Self::ItemThroughput, false) => choice(
                "Interval",
                80.0,
                "display_source.item_throughput.interval",
                "display_source.item_throughput.interval",
                &["second", "minute", "hour"],
            ),
            _ => None,
        }
    }

    /// `progressBarActive`
    fn is_bar(self, config: &Compound) -> bool {
        let mode = int(config, "Mode").unwrap_or(0);
        match self {
            Self::FillLevel | Self::RedstonePower => mode != 0,
            Self::KineticStress => mode == 0,
            _ => false,
        }
    }
}

/// What a source found.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    /// `provideLine`, without a line when it is `EMPTY_LINE`.
    Line(Option<String>),
    /// `provideEntries`, or the fluids in millibuckets.
    Entries(Vec<(i32, String)>),
    Boiler(BoilerText),
}

/// `BoilerData`'s part of the status: the level, then size, water and heat.
#[derive(Clone, Debug, PartialEq)]
struct BoilerText {
    level: String,
    bars: [[i32; 5]; 3],
    values: [i32; 3],
}

const BOILER_LABELS: [(&str, &str); 3] = [("Size", "....... "), ("Water", "... "), ("Heat", "...... ")];

impl BoilerText {
    /// The four lines for anything but a Display Board.
    fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!("Boiler:  {}", self.level)];
        for ((label, dots), bars) in BOILER_LABELS.iter().zip(&self.bars) {
            lines.push(format!("{label}{dots}{}", "|".repeat(bars.iter().sum::<i32>().max(0) as usize)));
        }
        lines
    }

    /// `blockComponent` behind labels of the same width.
    fn flaps(&self) -> Vec<Vec<String>> {
        let (low, high) = (self.values.into_iter().min().unwrap_or(0), self.values.into_iter().max().unwrap_or(0));
        let mut lines = vec![vec![format!("Boiler Status:  {}", self.level)]];
        for ((label, _), value) in BOILER_LABELS.iter().zip(self.values) {
            let run = |c: &str, n: i32| c.repeat(n.max(0) as usize);
            let bar = run("\u{2588}", low) + &run("\u{2592}", value - low) + &run("\u{2591}", high - value);
            lines.push(vec![format!("{label:>5}"), bar]);
        }
        lines
    }
}

// ---------------------------------------------------------------------------------------------
// Targets
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Board,
    Nixie,
    Sign,
    Lectern,
}

impl Target {
    /// `DisplayTarget.get`
    pub fn at(state: &str) -> Option<Self> {
        match id_of(state) {
            "minecraft:lectern" => Some(Self::Lectern),
            id if id.ends_with("_sign") => Some(Self::Sign),
            _ if boards::is(state) => Some(Self::Board),
            _ if crate::nixie::is(state) => Some(Self::Nixie),
            _ => None,
        }
    }

    /// `provideStats`: rows and columns.
    pub fn size(self, host: &dyn Host, level: LevelRef, pos: Pos) -> (usize, usize) {
        match self {
            Self::Sign => (4, 15),
            Self::Lectern => (50, 256),
            Self::Nixie => {
                let there = |pos| block_string(host, level, pos);
                (1, 2 * there(pos).map_or(0, |state| crate::nixie::row(pos, &state, there).len()))
            }
            Self::Board => board_at(host, level, pos)
                .map_or((1, 1), |(_, b)| (b.height as usize * 2, max_chars(b.width, 0))),
        }
    }

    /// `getMultiblockBounds`
    pub fn bounds(self, host: &dyn Host, level: LevelRef, pos: Pos) -> Option<([Pos; 2], bool)> {
        let there = |pos| block_string(host, level, pos);
        match self {
            Self::Nixie => {
                let row = crate::nixie::row(pos, &there(pos)?, there);
                Some(([*row.first()?, *row.last()?], true))
            }
            Self::Board => {
                let (first, board) = board_at(host, level, pos)?;
                let right = boards::right_of(&there(first)?).vector();
                let far = right.map(|v| v * (board.width - 1));
                Some(([first, add(first, [far[0], 1 - board.height, far[2]])], false))
            }
            _ => None,
        }
    }
}

/// `DisplayBoardTarget.getController`
fn board_at(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<(Pos, Board)> {
    let there = |pos| block_string(host, level, pos);
    let first = boards::controller(&there(pos)?, pos, there)?;
    Some((first, Board::read(&host.block_entity(level, first)?.data(host)?)))
}

// ---------------------------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------------------------

/// Everything but the words that decides how they are written.
struct Page<'a> {
    source: Source,
    target: Target,
    config: &'a Compound,
    rows: usize,
    columns: usize,
}

/// `EMPTY_LINE`'s way out, and `shorten`.
fn shorten(n: i32) -> [String; 2] {
    match n {
        1_000_000.. => [(n / 1_000_000).to_string(), "m ".into()],
        1000.. => [(n / 1000).to_string(), "k ".into()],
        _ => [n.to_string(), " ".into()],
    }
}

/// `FluidFormatter.asComponents`
fn fluid_amount(n: i32, shorten: bool) -> [String; 2] {
    if shorten && n >= 1000 {
        return [format!("{:.1}", f64::from(n) / 1000.0), "B".into()];
    }
    [n.to_string(), "mB".into()]
}

impl Page<'_> {
    fn label(&self) -> Option<String> {
        self.source.labels(Some(self.target)).then(|| text(self.config, "Label")).flatten().filter(|l| !l.is_empty())
    }

    fn shortens(&self) -> bool {
        self.source != Source::DeathCount && int(self.config, "Format").unwrap_or(0) == 0
    }

    /// `createComponentsFromEntry`
    fn entry(&self, (n, name): &(i32, String)) -> Vec<String> {
        let name = format!("{name} ");
        if self.source == Source::ListFluids {
            let [amount, unit] = fluid_amount(*n, self.shortens());
            return vec![amount, unit, name];
        }
        let first = self.source.value_first();
        if self.shortens() {
            let [n, unit] = shorten(*n);
            return if first { vec![n, unit, name] } else { vec![name, n, unit] };
        }
        if first { vec![format!("{n} "), name] } else { vec![name, format!("{n} ")] }
    }

    /// `provideText`
    fn lines(&self, found: &Found) -> Vec<String> {
        let book = self.target == Target::Lectern;
        match found {
            Found::Line(None) => vec![String::new()],
            Found::Line(Some(line)) => {
                vec![self.label().map_or_else(|| line.clone(), |label| format!("{label} {line}"))]
            }
            Found::Entries(entries) => {
                let lines: Vec<String> = entries.iter().map(|e| self.entry(e).concat()).collect();
                if !book {
                    return if lines.is_empty() { vec![String::new()] } else { lines };
                }
                let pages: Vec<String> = lines.chunks(ENTRIES_PER_PAGE).map(|page| page.join("\n")).collect();
                if pages.is_empty() { vec![String::new()] } else { pages }
            }
            Found::Boiler(_) if self.rows < 2 => vec!["Not enough space for Boiler Status".into()],
            Found::Boiler(_) if self.rows < 4 => vec!["Not enough space ".into(), "for Boiler Status".into()],
            Found::Boiler(boiler) if book => vec![boiler.lines().join("\n")],
            Found::Boiler(boiler) => boiler.lines(),
        }
    }

    /// `provideFlapDisplayText`, and whether a boiler's status had too little space.
    fn flaps(&self, found: &Found) -> (Vec<Vec<String>>, bool) {
        match found {
            Found::Line(line) => {
                let line = line.clone().unwrap_or_default();
                let label = self.label().map(|label| format!("{label} "));
                (vec![label.into_iter().chain([line]).collect()], false)
            }
            Found::Entries(entries) => (entries.iter().map(|e| self.entry(e)).collect(), false),
            Found::Boiler(boiler) => {
                let lines = boiler.flaps();
                let bar = lines[1][1].chars().count() as f32;
                if self.rows < 4 || (self.columns as f32 * MONOSPACE) < 6.0 * MONOSPACE + bar * WIDE {
                    let small = ["Not enough space ", "for Boiler Status"].map(|s| vec![s.to_owned()]);
                    return (small.to_vec(), true);
                }
                (lines, false)
            }
        }
    }

    /// `loadFlapDisplayLayout` for the text's line `index`, on a board of this width.
    fn layout(&self, found: &Found, small: bool, index: usize, width: i32) -> (String, Vec<Section>) {
        let section = |chars: usize, cycle: &str| Section {
            width: chars as f32 * MONOSPACE,
            cycle: cycle.into(),
            ..Section::default()
        };
        let all = max_chars(width, 0);
        let default = || ("Default".to_owned(), vec![section(all, "alphabet")]);
        let with_gap = max_chars(width, 1);
        match found {
            Found::Line(line) => {
                let bar = self.source.is_bar(self.config);
                let numeric = line.as_ref().is_some_and(|l| l.parse::<i32>().is_ok());
                let (key, cycle) = match self.source {
                    _ if bar => ("Progress", "pixel"),
                    Source::PackageAddress | Source::CountFluids | Source::EntityName => ("Default", "alphabet"),
                    Source::NixieTube if !numeric => ("Default", "alphabet"),
                    Source::TimeOfDay | Source::StopWatch => ("Instant", "instant"),
                    Source::ItemNames => ("Number", "alphabet"),
                    _ => ("Number", "numeric"),
                };
                let value = |chars| Section { wide: bar, ..section(chars, cycle) };
                let Some(label) = self.label() else { return (key.into(), vec![value(all)]) };
                let length = label.chars().count();
                let mut sections = vec![section(all.min(length + 1), "alphabet")];
                if length + 1 < all {
                    sections.push(value(all - length - 1));
                }
                (format!("{length}_Labeled_{key}"), sections)
            }
            Found::Entries(entries) if self.source == Source::ListFluids => {
                let highest = entries.iter().map(|e| e.0).max().unwrap_or(0);
                let [amount, unit] = fluid_amount(highest, self.shortens());
                let length = amount.len() + 1 + unit.len();
                let digits = with_gap.min(length.saturating_sub(2).max(3));
                let value = Section { right: true, ..section(digits, "number") };
                let unit = Section { single: true, gap: true, ..section(2, "fluid_units") };
                let name = section(with_gap.saturating_sub(digits + 2), "alphabet");
                (format!("FluidList_{length}"), vec![value, unit, name])
            }
            Found::Entries(entries) => {
                let first = self.source.value_first();
                let short = self.shortens();
                let highest = entries.iter().map(|e| e.0).max().unwrap_or(0);
                let format = match highest {
                    _ if short => 0,
                    1.. => 4.max(1 + highest.ilog10() as usize),
                    _ => 4,
                };
                let digits = with_gap.min(format.max(3));
                let name = Section {
                    gap: !first,
                    ..section(with_gap.saturating_sub(digits + usize::from(short)), "alphabet")
                };
                let value = Section { gap: !short && first, right: true, ..section(digits, "number") };
                let suffix = short.then(|| Section { gap: first, ..section(1, "shortened_numbers") });
                let numbers = [value].into_iter().chain(suffix);
                let sections = if first { numbers.chain([name]).collect() } else { [name].into_iter().chain(numbers).collect() };
                (format!("ValueList_{first}_{format}"), sections)
            }
            Found::Boiler(_) if index == 0 || small => default(),
            Found::Boiler(_) => {
                let label = Section { gap: true, ..section(5, "alphabet") };
                let symbols = Section { wide: true, ..section(with_gap.saturating_sub(5), "pixel") };
                ("Boiler".into(), vec![label, symbols])
            }
        }
    }

    /// `PercentOrProgressBarDisplaySource.provideLine`
    fn progress(&self, progress: f32) -> Option<String> {
        if !self.source.is_bar(self.config) {
            let percent = format!("{}%", ((progress * 100.0) as i32).clamp(0, 100));
            return Some(match self.source {
                Source::RedstonePower => ((progress * 15.0) as i32).to_string(),
                Source::KineticStress if int(self.config, "Mode") != Some(1) => {
                    format!("{}{}su", number(progress), if self.target == Target::Board { " " } else { "" })
                }
                _ => percent,
            });
        }
        let label = text(self.config, "Label").filter(|l| !l.is_empty()).map_or(0, |l| l.chars().count() + 1);
        let mut length = (self.columns as i32 - label as i32).min(128);
        match self.target {
            Target::Sign => length = (length as f32 * 6.0 / 9.0) as i32,
            Target::Board => length = (length as f32 * MONOSPACE / WIDE) as i32,
            _ => {}
        }
        if length < 1 {
            return None;
        }
        let full = (progress.clamp(0.0, 1.0) * length as f32) as usize;
        Some("\u{2588}".repeat(full) + &"\u{2592}".repeat(length as usize - full))
    }
}

// ---------------------------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------------------------

/// `EnchantPowerDisplaySource`: what the lowest offer would cost.
fn enchanting(host: &dyn Host, level: LevelRef, pos: Pos, mut random: impl FnMut(i32) -> i32) -> i32 {
    let id_at = |at: Pos| block_string(host, level, at).unwrap_or_default();
    let mut shelves = 0;
    for (x, z) in (-2..=2).flat_map(|x| (-2..=2).map(move |z| (x, z))).filter(|(x, z): &(i32, i32)| x.abs() == 2 || z.abs() == 2) {
        for y in 0..=1 {
            let clear = crate::is_replaceable_state(&id_at(add(pos, [x / 2, y, z / 2])));
            shelves += i32::from(clear && id_of(&id_at(add(pos, [x, y, z]))) == "minecraft:bookshelf");
        }
    }
    let shelves = shelves.min(15);
    (random(8) + 1 + (shelves >> 1) + random(shelves + 1)).max(shelves * 2)
}

/// `provideLine`, `provideEntries` and the boiler's status. `along` is the way from the link to its
/// source.
fn gather(
    host: &mut dyn ServerHost,
    level: LevelRef,
    link: Pos,
    pos: Pos,
    along: Dir,
    page: &Page<'_>,
) -> Found {
    let config = page.config;
    let limit = page.rows * if page.target == Target::Lectern { ENTRIES_PER_PAGE } else { 1 };
    // These ask the game for what its hooks may ask us in turn, so the state isn't held.
    match page.source {
        Source::RedstonePower => {
            let held = block_string(&*host, level, pos).and_then(|s| prop(&s, "power")?.parse().ok()).unwrap_or(0);
            let power = level.direct_signal_to(&*host, pos).unwrap_or(0).max(held);
            return Found::Line(page.progress(power as f32 / 15.0));
        }
        Source::EnchantPower => {
            let mut seed = level.game_time(&*host).unwrap_or(0) as u64 ^ 0x5DEE_CE66;
            let random = |bound: i32| {
                seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
                ((seed >> 33) % bound.max(1) as u64) as i32
            };
            return Found::Line(Some(enchanting(&*host, level, pos, random).to_string()));
        }
        Source::TimeOfDay => {
            let runs = state().lock().is_ok_and(|st| st.kinetics.nodes.get(&pos).is_some_and(|n| n.rpm != 0.0));
            let half = int(config, "Cycle").unwrap_or(0) == 0;
            let natural = crate::fixtures::natural(&*host, level);
            let line = runs.then(|| {
                crate::fixtures::clock_text(level.day_time(&*host).unwrap_or(0), half, natural, crate::package_entity::unit)
            });
            return Found::Line(Some(line.unwrap_or_else(|| "--:--".into())));
        }
        Source::EntityName => {
            let name = crate::seats::rider(&*host, level, pos).and_then(|e| e.name(&*host));
            return Found::Line(name);
        }
        Source::StopWatch => {
            let now = level.game_time(&*host).unwrap_or(0);
            return Found::Line(Some(crate::fixtures::stop_watch(now - long(config, "StartTime").unwrap_or(now))));
        }
        Source::NixieTube => {
            let data = host.block_entity(level, pos).and_then(|e| e.data(&*host));
            return Found::Line(data.map(|data| crate::nixie::full_text(&data)));
        }
        Source::DeathCount => {
            let players = host.players().server_players();
            let mut deaths: Vec<(i32, String)> = players
                .into_iter()
                .filter_map(|p| {
                    let deaths = p.stat(&*host, StatType::Custom, "minecraft:deaths")?;
                    Some((deaths, p.entity().name(&*host)?))
                })
                .collect();
            deaths.sort_by_key(|d| -d.0);
            deaths.truncate(limit);
            return Found::Entries(deaths);
        }
        _ => {}
    }
    let Ok(mut guard) = state().lock() else { return Found::Line(None) };
    let st = &mut *guard;
    match page.source {
        Source::ItemNames => {
            let mut names = String::new();
            let mut at = pos;
            for _ in 0..32 {
                let mut stack = None;
                if st.belts.segment(at).is_some() {
                    let last = std::cell::RefCell::new(None);
                    st.belts.any_centred(at, 0.25, |item| {
                        *last.borrow_mut() = Some(item.clone());
                        false
                    });
                    stack = last.into_inner();
                } else if block_string(&*host, level, at).is_some_and(|s| id_of(&s) == "create:depot") {
                    let held = st.storage.depots.get(&at).filter(|_| st.storage.depot_ready(at));
                    stack = held.and_then(|h| h.stack(&*host));
                } else {
                    break;
                }
                names.extend(stack.map(|s| item_name(&*host, &st.item_names, &s)));
                at = add(at, along.vector());
            }
            Found::Line(Some(names))
        }
        Source::Boiler => {
            let Some((tank, _)) = st.storage.tanks.tank(pos) else { return Found::Entries(Vec::new()) };
            let Some((boiler, width, height, _)) = st.storage.tanks.boiler_mut(tank) else {
                return Found::Entries(Vec::new());
            };
            let size = width * width * height;
            let level = match boiler.level(size) {
                _ if boiler.is_passive(size) => "Passive".to_owned(),
                0 => "Idle".to_owned(),
                MAX_LEVEL => "Max".to_owned(),
                n => format!("Lvl {n}"),
            };
            let heat = if boiler.passive { 1 } else { boiler.heat };
            let values = [crate::engine::boiler::Boiler::for_size(size), boiler.for_water(), heat];
            Found::Boiler(BoilerText { level, bars: values.map(|v| boiler.bars(size, v)), values })
        }
        Source::FillLevel => {
            let threshold = redstone().watchers.get(&pos).and_then(|w| match &w.kind {
                Kind::Threshold(t) => Some((t.level, t.min, t.max)),
                Kind::Smart(_) | Kind::Hatch => None,
            });
            Found::Line(threshold.and_then(|(now, min, max)| {
                page.progress(0f32.max((now - min) as f32 / (max - min) as f32))
            }))
        }
        Source::KineticSpeed => {
            let speed = st.kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm);
            let speed = if int(config, "Directional").unwrap_or(0) == 0 { speed.abs() } else { speed };
            Found::Line(Some(format!("{} RPM", number(speed))))
        }
        Source::KineticStress => {
            let (stress, capacity) =
                st.kinetics.nodes.get(&pos).map_or((0.0, 0.0), |n| (n.stress_used, n.stress_capacity));
            let value = match int(config, "Mode").unwrap_or(0) {
                _ if capacity == 0.0 => 0.0,
                0 | 1 => stress / capacity,
                2 => stress,
                3 => capacity,
                4 => capacity - stress,
                _ => 0.0,
            };
            Found::Line(page.progress(value))
        }
        Source::AccumulateItems => Found::Line(Some(int(config, "Collected").unwrap_or(0).to_string())),
        Source::ItemThroughput => {
            let interval = 20.0 * 60f64.powi(int(config, "Interval").unwrap_or(0));
            let rate = if get(config, "Inactive").is_some() { 0.0 } else { float(config, "Rate").unwrap_or(0.0) };
            Found::Line(Some(number((f64::from(rate) * interval) as f32)))
        }
        Source::CountItems | Source::ListItems | Source::PackageAddress => {
            let Some(at) = watched(&*host, level, pos) else { return Found::Line(None) };
            let Some(watcher) = redstone().watchers.get(&pos).cloned() else { return Found::Line(None) };
            if let Some(conveyor) = st.chains.all.get(&at).filter(|_| page.source == Source::PackageAddress) {
                let package = conveyor.looping.iter().find(|p| watcher.passes(p.item.payload.item()));
                return Found::Line(package.map(|p| p.address.clone()));
            }
            let CreateState { storage, belts, item_names, .. } = st;
            let mut stacks: Vec<(i32, ItemStack)> = Vec::new();
            if let Some(mut items) = Inventory::whole(host, level, storage, Some(belts), item_names, at) {
                for slot in 0..items.slots() {
                    let stack = items.stack(slot).filter(|s| s.count > 0 && watcher.passes(s.payload.item()));
                    stacks.extend(stack.map(|s| (s.count as i32, s.payload)));
                }
            }
            match page.source {
                Source::CountItems => Found::Line(Some(stacks.iter().map(|s| s.0).sum::<i32>().to_string())),
                Source::PackageAddress => {
                    let is_package = |s: &ItemStack| resolve_name(item_names, s).is_some_and(crate::packages::is_package);
                    let package = stacks.into_iter().find(|s| is_package(&s.1));
                    Found::Line(package.map(|p| crate::packages::address(&*host, &p.1).unwrap_or_default()))
                }
                _ => {
                    let mut kinds: Vec<(i32, ItemStack)> = Vec::new();
                    for (count, stack) in stacks {
                        let same = |k: &&mut (i32, ItemStack)| {
                            k.1.item() == stack.item() && k.1.components() == stack.components()
                        };
                        match kinds.iter_mut().find(same) {
                            Some(kind) => kind.0 += count,
                            None => kinds.push((count, stack)),
                        }
                    }
                    kinds.sort_by_key(|k| -k.0);
                    kinds.truncate(limit);
                    let name = |s: &ItemStack| item_name(&*host, item_names, s);
                    Found::Entries(kinds.iter().map(|(n, s)| (*n, name(s))).collect())
                }
            }
        }
        // `FactoryGaugeDisplaySource`
        Source::GaugeStatus => {
            let gauges = st.gauges.all.linked_to(link).take(limit);
            Found::Entries(gauges.map(|(_, gauge)| {
                let name = gauge.filter.as_ref().map(|f| item_name(&*host, &st.item_names, f));
                let name = name.unwrap_or_else(|| name_of("minecraft:air", || "Air".into()));
                (gauge.in_storage as i32, format!("{} {name}", gauge.mark()))
            }).collect())
        }
        Source::CountFluids | Source::ListFluids => {
            let filter = redstone().watchers.get(&pos).and_then(|w| w.filter.clone());
            let wanted = filter.map(|f| resolve_name(&st.item_names, &f).unwrap_or_default().to_owned());
            let tanks = watched(&*host, level, pos).and_then(|at| observers::tanks(st, at));
            let list = page.source == Source::ListFluids;
            let Some(tanks) = tanks else {
                return if list { Found::Entries(Vec::new()) } else { Found::Line(None) };
            };
            let mut fluids: BTreeMap<String, i32> = BTreeMap::new();
            for (id, n) in tanks.into_iter().filter_map(|t| t.0).filter(|f| f.1 > 0) {
                if observers::lets_fluid(wanted.as_deref(), &id) {
                    *fluids.entry(id).or_default() += n;
                }
            }
            if !list {
                return Found::Line(Some(fluid_amount(fluids.values().sum(), false).join(" ")));
            }
            let mut fluids: Vec<(i32, String)> =
                fluids.into_iter().map(|(id, n)| (n, name_of(&id, || crate::recipes::display_fluid_name(&id).to_owned()))).collect();
            fluids.sort_by_key(|f| -f.0);
            fluids.truncate(limit);
            Found::Entries(fluids)
        }
        _ => Found::Line(None),
    }
}

fn resolve_name<'a>(names: &'a HashMap<ItemKey, String>, stack: &ItemStack) -> Option<&'a str> {
    names.get(&stack.item()).map(String::as_str)
}

/// Names in the player's language. Only the client has them: it looks up those that are asked for.
static NAMES: Mutex<BTreeMap<String, Option<String>>> = Mutex::new(BTreeMap::new());

fn name_of(id: &str, english: impl FnOnce() -> String) -> String {
    let Ok(mut names) = NAMES.lock() else { return english() };
    names.entry(id.to_owned()).or_default().clone().unwrap_or_else(english)
}

fn item_name(host: &dyn Host, names: &HashMap<ItemKey, String>, stack: &ItemStack) -> String {
    let given = stack.display_name_plain(host).filter(|name| !name.is_empty());
    let id = resolve_name(names, stack).unwrap_or_default();
    given.unwrap_or_else(|| name_of(id, || crate::recipes::display_item_name(id)))
}

fn look_up_names(host: &dyn ClientHost) {
    let Ok(mut names) = NAMES.lock() else { return };
    for (id, name) in names.iter_mut().filter(|(_, name)| name.is_none()) {
        let key = id.replacen(':', ".", 1);
        *name = ["item", "block", "fluid"].iter().find_map(|kind| host.translate(&format!("{kind}.{key}")));
    }
}

/// What the Smart Observer at `pos` looks at.
fn watched(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<Pos> {
    Some(add(pos, observers::looks(&block_string(host, level, pos)?).vector()))
}

/// `itemReceived` of both sources a tunnel has. True when there is something new to show.
fn received(source: Source, config: &mut Compound, amount: i32, now: i64) -> bool {
    if source == Source::AccumulateItems {
        let all = int(config, "Collected").unwrap_or(0) + amount;
        put_int(config, "Collected", all);
        return true;
    }
    let Some(before) = long(config, "LastReceived") else {
        put(config, "LastReceived", Tag::Long(now));
        return false;
    };
    const POOL: usize = 10;
    let mut rates: Vec<f32> = match get(config, "PrevRates") {
        Some(Tag::List(list)) => list.iter().filter_map(|t| if let Tag::Float(v) = t { Some(f32::from_bits(*v)) } else { None }).collect(),
        _ => Vec::new(),
    };
    if rates.len() != POOL {
        rates = vec![-1.0; POOL];
    }
    let index = int(config, "Index").unwrap_or(0) as usize % POOL;
    rates[index] = (f64::from(amount) / (now - before) as f64) as f32;
    let valid: Vec<f32> = rates.iter().copied().filter(|r| *r >= 0.0).collect();
    config.remove(&"Rate".into());
    if !valid.is_empty() {
        put_float(config, "Rate", valid.iter().sum::<f32>() / valid.len() as f32);
    }
    config.remove(&"Inactive".into());
    put_int(config, "LastReceivedAmount", amount);
    put(config, "LastReceived", Tag::Long(now));
    put_int(config, "Index", index as i32 + 1);
    put(config, "PrevRates", Tag::List(rates.into_iter().map(|r| Tag::Float(r.to_bits())).collect()));
    true
}

/// The rest of `ItemThroughputDisplaySource.provideLine`: no items for too long.
fn grow_idle(config: &mut Compound, now: i64) {
    let rate = f64::from(float(config, "Rate").unwrap_or(0.0)) * 20.0 * 60f64.powi(int(config, "Interval").unwrap_or(0));
    let since = now - long(config, "LastReceived").unwrap_or(0);
    let between = f64::from(int(config, "LastReceivedAmount").unwrap_or(0)) / rate;
    if rate > 0.0 && since > 0 && since as f64 > between * 2.0 {
        put(config, "Inactive", Tag::Byte(1));
    }
}

fn long(c: &Compound, key: &str) -> Option<i64> {
    match get(c, key)? {
        Tag::Long(v) => Some(*v),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------------------------

/// `DisplayTarget.reserve` and `isReserved`. The first line can't be reserved.
fn reserve(target: Pos, line: usize, link: Pos) {
    if line > 0
        && let Ok(mut st) = state().lock()
    {
        st.links.reserved.insert((target, line), link);
    }
}

fn is_reserved(host: &dyn Host, level: LevelRef, target: Pos, line: usize, link: Pos) -> bool {
    let holder = state().lock().ok().and_then(|st| st.links.reserved.get(&(target, line)).copied());
    let Some(holder) = holder else { return false };
    if holder != link && block_string(host, level, holder).is_some_and(|s| id_of(&s) == ID) {
        return true;
    }
    if let Ok(mut st) = state().lock() {
        st.links.reserved.remove(&(target, line));
    }
    false
}

/// A link that writes: where it is, where it writes, and from which line on.
#[derive(Clone, Copy)]
struct Writer {
    link: Pos,
    target: Pos,
    line: usize,
}

/// `acceptFlapText`
fn write_board(host: &mut dyn ServerHost, level: LevelRef, by: Writer, page: &Page<'_>, found: &Found) {
    let Some((first, mut board)) = board_at(&*host, level, by.target) else { return };
    let runs = state().lock().is_ok_and(|st| boards::runs(&st, first));
    if !runs {
        return;
    }
    let old = board.clone();
    let (lines, small) = page.flaps(found);
    for (i, row) in (by.line..board.lines.len()).enumerate() {
        if i == 0 {
            reserve(first, row, by.link);
        } else if is_reserved(&*host, level, first, row, by.link) || board.lines[row].manual {
            break;
        }
        let Some(texts) = lines.get(i) else {
            if page.source.single() {
                break;
            }
            board.write_by_hand(row, None);
            continue;
        };
        let (key, sections) = page.layout(found, small, i, board.width);
        let line = &mut board.lines[row];
        if line.key != key {
            (line.key, line.sections) = (key, sections);
        }
        for (section, text) in line.sections.iter_mut().zip(texts) {
            section.text = Some(text.clone());
        }
    }
    if board != old
        && let Some(entity) = host.block_entity(level, first)
    {
        let _ = entity.replace_data(host, board.write());
    }
}

/// `SignDisplayTarget.acceptText`, on both sides.
fn write_sign(host: &mut dyn ServerHost, level: LevelRef, by: Writer, lines: &[String]) {
    let Some(entity) = host.block_entity(level, by.target) else { return };
    let Some(data) = entity.data(&*host) else { return };
    let state = block_string(&*host, level, by.target).unwrap_or_default();
    // `getMaxTextLineWidth`
    let most = if state.contains("hanging_sign") { 60 } else { 90 };
    let mut rows = Vec::new();
    for (i, line) in lines.iter().enumerate().take(4usize.saturating_sub(by.line)) {
        let row = i + by.line;
        if i == 0 {
            reserve(by.target, row, by.link);
        } else if is_reserved(&*host, level, by.target, row, by.link) {
            break;
        }
        rows.push((row, line.chars().take(most).collect::<String>()));
    }
    let mut new = Compound::new();
    for side in ["front_text", "back_text"] {
        let mut words = child(&data, side).cloned().unwrap_or_default();
        let mut messages: Vec<Tag> = match get(&words, "messages") {
            Some(Tag::List(list)) => list.iter().cloned().collect(),
            _ => Vec::new(),
        };
        messages.resize(4, Tag::String("".into()));
        for (row, line) in &rows {
            messages[*row] = Tag::String(line.as_str().into());
        }
        put(&mut words, "messages", Tag::List(messages));
        put(&mut new, side, Tag::Compound(words));
    }
    if ["front_text", "back_text"].iter().any(|side| child(&data, side) != child(&new, side)) {
        let _ = entity.merge_data(host, new);
    }
}

/// `LecternDisplayTarget.acceptText`: a book and quill becomes a printed book first.
fn write_lectern(host: &mut dyn ServerHost, level: LevelRef, by: Writer, lines: &[String]) {
    const WRITTEN: &str = "minecraft:written_book_content";
    let Some(entity) = host.block_entity(level, by.target) else { return };
    let Some(data) = entity.data(&*host) else { return };
    let Some(mut book) = child(&data, "Book").cloned() else { return };
    let mut components = child(&book, "components").cloned().unwrap_or_default();
    let raw = |words: Tag| {
        let mut page = Compound::new();
        put(&mut page, "raw", words);
        Tag::Compound(page)
    };
    let pages_of = |c: &Compound| match get(c, "pages") {
        Some(Tag::List(list)) => list.iter().cloned().collect(),
        _ => Vec::new(),
    };
    let (mut content, mut pages): (Compound, Vec<Tag>) = match text(&book, "id").as_deref() {
        Some("minecraft:writable_book") => {
            let written = child(&components, "minecraft:writable_book_content").map(pages_of).unwrap_or_default();
            let mut content = Compound::new();
            put(&mut content, "title", raw(Tag::String("Printed Book".into())));
            put_text(&mut content, "author", "Data Gatherer");
            put_int(&mut content, "generation", 0);
            put(&mut content, "resolved", Tag::Byte(1));
            put_text(&mut book, "id", "minecraft:written_book");
            components = Compound::new();
            (content, written)
        }
        Some("minecraft:written_book") => {
            let content = child(&components, WRITTEN).cloned().unwrap_or_default();
            let pages = pages_of(&content);
            (content, pages)
        }
        _ => return,
    };
    let mut i = 0;
    while i < by.line + lines.len() && i < 50 {
        let words = |i: usize| raw(Tag::String(lines[i - by.line].as_str().into()));
        if pages.len() <= i {
            pages.push(if i < by.line { raw(Tag::String("".into())) } else { words(i) });
        } else if i >= by.line {
            if i == by.line {
                reserve(by.target, i, by.link);
            } else if is_reserved(&*host, level, by.target, i - by.line, by.link) {
                break;
            }
            pages[i] = words(i);
        }
        i += 1;
    }
    put(&mut content, "pages", Tag::List(pages));
    put(&mut components, WRITTEN, Tag::Compound(content));
    put(&mut book, "components", Tag::Compound(components));
    if child(&data, "Book") != Some(&book) {
        let mut new = Compound::new();
        put(&mut new, "Book", Tag::Compound(book));
        put_int(&mut new, "Page", 0);
        let _ = entity.merge_data(host, new);
    }
}

// ---------------------------------------------------------------------------------------------
// The block
// ---------------------------------------------------------------------------------------------

/// What a link remembers between two ticks.
#[derive(Clone, Debug, Default)]
struct Timer {
    refresh: u32,
    /// What a source that tells its links showed last.
    seen: Option<String>,
    /// How many items had gone through the tunnel, and how many stacks.
    passed: Option<[u64; 2]>,
}

/// What the window sends.
#[derive(Clone, Debug)]
pub struct Edit {
    pub player: u128,
    pub pos: Pos,
    pub config: Compound,
    pub line: i32,
}

#[derive(Default)]
pub struct Links {
    timers: HashMap<Pos, Timer>,
    /// The first block of a target and its line, and the link that writes there.
    reserved: HashMap<(Pos, usize), Pos>,
    pub edits: Vec<Edit>,
    /// Where a new link points.
    placing: HashMap<Pos, Pos>,
    /// `LinkWithBulbBlockEntity.glow` on the client, a tick ago and now, and the pulse it is from.
    pub glow: HashMap<Pos, Bulb>,
}

#[derive(Clone, Copy, Debug)]
pub struct Bulb {
    pub glow: [f32; 2],
    pub facing: Dir,
    pulse: i32,
}

pub fn facing_of(state: &str) -> Dir {
    prop(state, "facing").and_then(dir).unwrap_or(Dir::Up)
}

fn offset(data: &Compound) -> Pos {
    match get(data, "TargetOffset") {
        Some(Tag::IntArray(v)) if v.len() == 3 => [v[0], v[1], v[2]],
        _ => [0; 3],
    }
}

/// What is kept of a link: its settings, where it points and the line.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub config: Compound,
    pub source: Option<Source>,
    pub source_state: String,
    pub source_pos: Pos,
    pub target: Option<Target>,
    pub target_state: String,
    pub target_pos: Pos,
    pub line: i32,
}

/// `getSourcePosition`: a Factory Gauge connected to the link, or the block it is on.
fn source_of(link: Pos, facing: Dir) -> Pos {
    let gauge = state().lock().ok().and_then(|st| st.gauges.all.linked_to(link).next().map(|(at, _)| at.pos));
    gauge.unwrap_or_else(|| add(link, facing.opposite().vector()))
}

/// `None` when it points nowhere.
pub fn settings(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<Settings> {
    let there = |pos| block_string(host, level, pos).unwrap_or_default();
    let data = host.block_entity(level, pos)?.data(host)?;
    let offset = offset(&data);
    if offset == [0; 3] {
        return None;
    }
    let source_pos = source_of(pos, facing_of(&there(pos)));
    let target_pos = add(pos, offset);
    let (source_state, target_state) = (there(source_pos), there(target_pos));
    let config = child(&data, "Source").cloned().unwrap_or_default();
    Some(Settings {
        source: Source::chosen(&config, &source_state),
        config,
        source_state,
        source_pos,
        target: Target::at(&target_state),
        target_state,
        target_pos,
        line: int(&data, "TargetLine").unwrap_or(0),
    })
}

/// `updateGatheredData`: `config` gets what the source keeps there. False when nothing was sent.
fn transfer(host: &mut dyn ServerHost, level: LevelRef, link: Pos, along: Dir, set: &Settings) -> bool {
    let (Some(source), Some(target)) = (set.source, set.target) else { return false };
    let (rows, columns) = target.size(&*host, level, set.target_pos);
    let page = Page { source, target, config: &set.config, rows, columns };
    let found = gather(host, level, link, set.source_pos, along, &page);
    let by = Writer { link, target: set.target_pos, line: set.line.max(0) as usize };
    let lines = page.lines(&found);
    match target {
        Target::Board => write_board(host, level, by, &page, &found),
        Target::Sign => write_sign(host, level, by, &lines),
        Target::Lectern => write_lectern(host, level, by, &lines),
        Target::Nixie => {
            let show = crate::nixie::Click::Show(lines[0].clone());
            crate::nixie::click_server(host, level, by.target, &set.target_state, show);
        }
    }
    true
}

pub fn register(registrar: &mut dyn Registrar) {
    let kind = registrar.block_entity_type(ID).blocks(&[ID]).build();
    let _ = registrar.block_entity_part(&kind, LinkPart);
}

struct LinkPart;

impl BlockPart for LinkPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let face = dir_from_api(event.context.face);
        Some(event.state.with(&level.block_states(), "facing", face.name()).ok())
    }
}

impl BlockEntityPart for LinkPart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
            Some(HookId::BlockEntityUpdateTag),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.data_view().nbt().clone())
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let _in = dims::at(&*host);
        let pulse = int(event.entity.data_view().nbt(), "Pulse").unwrap_or(0);
        let Some(facing) = host.block_state_string(event.state).map(|s| facing_of(&s)) else { return };
        let Ok(mut st) = state().lock() else { return };
        let new = Bulb { glow: [0.0; 2], facing, pulse };
        let bulb = st.links.glow.entry(event.pos).or_insert(new);
        bulb.facing = facing;
        // `chase(0, 0.5, EXP)`
        let [_, now] = bulb.glow;
        bulb.glow = [now, if now < 1.0 / 256.0 { 0.0 } else { now * 0.5 }];
        if std::mem::replace(&mut bulb.pulse, pulse) != pulse {
            bulb.glow = [2.0; 2];
        }
    }

    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let entity = event.entity;
        let (Some(level), Some(pos)) = (entity.level(&*host), entity.position(&*host)) else { return };
        let _in = dims::at(&*host);
        let Some(block) = block_string(&*host, level, pos).filter(|s| id_of(s) == ID) else { return };
        let facing = facing_of(&block);
        let (placed, edits, mut timer) = {
            let Ok(mut st) = state().lock() else { return };
            let links = &mut st.links;
            let edits: Vec<Edit> = links.edits.extract_if(.., |e| e.pos == pos).collect();
            (links.placing.remove(&pos), edits, links.timers.remove(&pos).unwrap_or_default())
        };
        let Some(mut data) = entity.data(&*host) else { return };
        let mut dirty = false;
        if let Some(target) = placed {
            let offset = (0..3).map(|i| target[i] - pos[i]).collect();
            put(&mut data, "TargetOffset", Tag::IntArray(offset));
            dirty = true;
        }
        let mut send = false;
        for edit in edits {
            if host.player(edit.player).and_then(|p| p.may_build(&*host)) != Some(true) {
                continue;
            }
            // `DisplayLinkConfigurationPacket`
            put_int(&mut data, "TargetLine", edit.line);
            dirty = true;
            let id = text(&edit.config, "Id");
            let new = edit.config;
            if id.is_some() {
                let mut config = child(&data, "Source").cloned().unwrap_or_default();
                if text(&config, "Id") == id {
                    for (key, value) in new.iter() {
                        config.insert(key.clone(), value.clone());
                    }
                } else {
                    config = new;
                }
                put(&mut data, "Source", Tag::Compound(config));
                send = true;
            }
        }

        // `shouldBePowered`
        let was = prop(&block, "powered") == Some("true");
        let mut sides = Dir::ALL.into_iter().filter(|d| d.opposite() != facing);
        let powered = sides.any(|d| level.signal(&*host, add(pos, d.vector()), dir_to_api(d)).unwrap_or(0) > 0);
        if powered != was {
            crate::belt_hooks::set_state(host, level, pos, &with(&block, "powered", if powered { "true" } else { "false" }));
        }
        let along = facing.opposite();
        let source_pos = source_of(pos, facing);
        let source_state = block_string(&*host, level, source_pos).unwrap_or_default();
        let mut config = child(&data, "Source").cloned().unwrap_or_default();
        let source = Source::chosen(&config, &source_state);
        if let Some(source) = source {
            let now = level.game_time(&*host).unwrap_or(0);
            // `onNoLongerPowered`
            if was && !powered {
                if matches!(source, Source::AccumulateItems | Source::ItemThroughput) {
                    config.remove(&"Collected".into());
                }
                if source == Source::StopWatch {
                    put(&mut config, "StartTime", Tag::Long(now));
                }
                send = true;
            }
            if source == Source::StopWatch && long(&config, "StartTime").is_none() {
                put(&mut config, "StartTime", Tag::Long(now));
                dirty = true;
            }
            timer.refresh += 1;
            let passed = state().lock().ok().and_then(|st| st.tunnels.get(source_pos).map(|t| t.passed));
            let seen = tells(host, level, source, pos, source_pos, &source_state);
            // Connecting a gauge, or loading one, tells the link too, even one with a signal.
            let gauge = source == Source::GaugeStatus;
            let told = (gauge || timer.seen.is_some()) && seen != timer.seen;
            send |= gauge && told;
            timer.seen = seen;
            let due = !powered && (told || timer.refresh >= source.every());
            if timer.refresh >= source.every() {
                timer.refresh = 0;
            }
            send |= due;
            if let (Some(new), Some(old)) = (passed, timer.passed)
                && new[1] > old[1]
                && !powered
                && matches!(source, Source::AccumulateItems | Source::ItemThroughput)
            {
                send |= received(source, &mut config, (new[0] - old[0]) as i32, now);
                dirty = true;
            }
            timer.passed = passed;
            put(&mut data, "Source", Tag::Compound(config.clone()));
        }
        if send {
            timer.refresh = 0;
            let target_pos = add(pos, offset(&data));
            if level.is_loaded(&*host, target_pos) && level.is_loaded(&*host, source_pos) {
                if source.is_none() && !config.is_empty() {
                    config = Compound::new();
                }
                // What is written now still has the old rate.
                let mut kept = config.clone();
                if source == Some(Source::ItemThroughput) {
                    grow_idle(&mut kept, level.game_time(&*host).unwrap_or(0));
                }
                put(&mut data, "Source", Tag::Compound(kept));
                let target_state = block_string(&*host, level, target_pos).unwrap_or_default();
                let set = Settings {
                    config,
                    source,
                    source_state,
                    source_pos,
                    target: Target::at(&target_state),
                    target_state,
                    target_pos,
                    line: int(&data, "TargetLine").unwrap_or(0),
                };
                if transfer(host, level, pos, along, &set) {
                    let pulse = int(&data, "Pulse").unwrap_or(0).wrapping_add(1);
                    put_int(&mut data, "Pulse", pulse);
                }
                dirty = true;
            }
        }
        if dirty {
            let _ = entity.replace_data(host, data);
        }
        if let Ok(mut st) = state().lock() {
            st.links.timers.insert(pos, timer);
        }
    }
}

/// What makes a source call `notifyGatherers` when it changes, and a target its links.
fn tells(host: &dyn ServerHost, level: LevelRef, source: Source, link: Pos, pos: Pos, state: &str) -> Option<String> {
    match source {
        Source::NixieTube => host.block_entity(level, pos)?.data(host).map(|d| crate::nixie::full_text(&d)),
        Source::RedstonePower => prop(state, "power").map(str::to_owned),
        // `notifyRedstoneOutputs`
        Source::GaugeStatus => {
            let st = crate::state().lock().ok()?;
            let gauges = st.gauges.all.linked_to(link).map(|(at, g)| (at, g.satisfied, g.count, g.up_to));
            Some(format!("{:?}", gauges.collect::<Vec<_>>()))
        }
        Source::FillLevel => match &redstone().watchers.get(&pos)?.kind {
            Kind::Threshold(t) => Some(t.level.to_string()),
            Kind::Smart(_) | Kind::Hatch => None,
        },
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// The item
// ---------------------------------------------------------------------------------------------

const DATA: &str = "minecraft:custom_data";
/// `ClickToLinkData`
const SELECTED: &str = "create:click_to_link_data";

/// The block the item points at.
pub fn selected(host: &dyn Host, stack: &ItemStack) -> Option<(Pos, String)> {
    let saved = stack.to_saved_nbt(host)?;
    let link = child(child(child(&saved, "components")?, DATA)?, SELECTED)?;
    match get(link, "selected_pos")? {
        Tag::IntArray(v) if v.len() == 3 => Some(([v[0], v[1], v[2]], text(link, "selected_dim")?)),
        _ => None,
    }
}

fn pointed(host: &dyn Host, stack: &ItemStack, at: Option<(Pos, &str)>) -> Option<ItemStack> {
    let mut saved = stack.to_saved_nbt(host)?;
    let mut components = child(&saved, "components").cloned().unwrap_or_default();
    components.remove(&DATA.into());
    if let Some((pos, dimension)) = at {
        let mut link = Compound::new();
        put(&mut link, "selected_pos", Tag::IntArray(pos.into_iter().collect()));
        put_text(&mut link, "selected_dim", dimension);
        let mut custom = Compound::new();
        put(&mut custom, SELECTED, Tag::Compound(link));
        put(&mut components, DATA, Tag::Compound(custom));
    }
    put(&mut saved, "components", Tag::Compound(components));
    ItemStack::from_saved_nbt(host, &saved)
}

/// `ClickToLinkBlockItem.useOn` on a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Clear,
    Select,
    TooFar,
    /// A link that points nowhere.
    Invalid,
    /// Put down here, without using the block that was clicked.
    Place(Pos),
}

pub fn classify(
    host: &dyn Host,
    level: LevelRef,
    state: &str,
    pos: Pos,
    held: Option<(&str, &ItemStack)>,
    sneaking: bool,
    face: Dir,
) -> Option<Click> {
    // A link's own window comes first.
    if id_of(state) == ID && !sneaking {
        let wrench = held.is_some_and(|(id, _)| id == "create:wrench");
        return (!wrench && settings(host, level, pos).is_none()).then_some(Click::Invalid);
    }
    let (_, stack) = held.filter(|(id, _)| *id == ID)?;
    let Some((target, dimension)) = selected(host, stack) else { return Some(Click::Select) };
    if sneaking {
        return Some(Click::Clear);
    }
    let place = if crate::is_replaceable_state(state) { pos } else { add(pos, face.vector()) };
    let away: f64 = (0..3).map(|i| f64::from(target[i] - place[i]).powi(2)).sum();
    let near = away < RANGE * RANGE && host.dimension() == dimension;
    Some(if near { Click::Place(place) } else { Click::TooFar })
}

fn tell(host: &mut dyn ServerHost, player: PlayerRef, key: &str, plain: &str, color: &str) {
    let text = Text::translate_with_fallback(format!("create.display_link.{key}"), plain, Vec::new());
    let _ = player.action_bar(host, colored(text, color));
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, face: Dir, player: u128, click: Click) {
    let Some(who) = host.player(player) else { return };
    if click == Click::Invalid {
        return tell(host, who, "invalid", "Link has no valid target, try placing it again", "white");
    }
    let Some((slot, stack)) = hand_stack(&*host, who) else { return };
    let dimension = host.dimension().to_owned();
    let mut point = |host: &mut dyn ServerHost, at| {
        if let Some(new) = pointed(&*host, &stack, at) {
            let _ = who.set_inventory_slot(host, slot, Some(new));
        }
    };
    match click {
        Click::Clear => {
            point(host, None);
            tell(host, who, "clear", "Cleared position selection", "white");
        }
        Click::Select => {
            point(host, Some((pos, &dimension)));
            tell(host, who, "set", "Targeted position selected", "white");
        }
        Click::Invalid => {}
        Click::TooFar => tell(host, who, "too_far", "Targeted position is too far from here", "red"),
        Click::Place(place) => {
            let Some((target, _)) = selected(&*host, &stack) else { return };
            let free = block_string(&*host, level, place).is_some_and(|s| crate::is_replaceable_state(&s));
            let new = host.block_state_id(&format!("{ID}[facing={},powered=false]", face.name()));
            let (true, Some(new)) = (free && who.may_build(&*host) == Some(true), new) else { return };
            if let Ok(mut st) = state().lock() {
                st.links.placing.insert(place, target);
            }
            let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
            if level.set_block(host, place, new, flags).is_err() {
                if let Ok(mut st) = state().lock() {
                    st.links.placing.remove(&place);
                }
                return;
            }
            let at = place.map(|v| f64::from(v) + 0.5);
            let _ = level.play_sound(host, "minecraft:block.metal.place", at, SoundSource::Blocks, 1.0, 1.2);
            point(host, None);
            crate::consume_held_in_survival(host, player, ID);
            tell(host, who, "success", "Successfully bound to targeted position", "green");
        }
    }
}

pub fn client_tick(host: &dyn ClientHost) {
    look_up_names(host);
    let around = outline(host);
    if let (Some((low, high)), Ok(mut st)) = (around, state().lock()) {
        let shape = Shape::Part(low, high);
        let outline = Outline { shape, color: 0xFF_CB74, width: 1.0 / 16.0, faces: false };
        st.glue.outlines.show(Slot::Link, outline);
    }
}

/// `ClickToLinkBlockItem.clientTick`: the outline around what the held item points at.
fn outline(host: &dyn ClientHost) -> Option<([f64; 3], [f64; 3])> {
    let stack = host.local_held_stack(Hand::Main)?;
    if resolve_item_id(host, stack.item()).as_deref() != Some(ID) {
        return None;
    }
    let level = host.client_session().client_level()?;
    let (pos, _) = selected(host, &stack)?;
    let text = block_string(host, level, pos)?;
    let shape = |at: Pos| -> [[f64; 3]; 2] {
        let id = level.block_state(host, at);
        let shape = id.and_then(|id| level.block_shape(host, id, at, BlockShapeKind::Outline));
        let boxes = shape.unwrap_or_default();
        let edge = |end: usize, pick: fn(f64, f64) -> f64, from: f64| {
            std::array::from_fn(|i| boxes.iter().map(|b| b[i + end]).fold(from, pick))
        };
        if boxes.is_empty() {
            return [[0.0; 3], [1.0; 3]];
        }
        [edge(0, f64::min, 1.0), edge(3, f64::max, 0.0)]
    };
    let [low, high] = shape(pos);
    let (ends, _) = Target::at(&text).and_then(|t| t.bounds(host, level, pos)).unwrap_or(([pos, pos], false));
    let from: Pos = std::array::from_fn(|i| ends[0][i].min(ends[1][i]));
    let to: Pos = std::array::from_fn(|i| ends[0][i].max(ends[1][i]));
    Some((
        std::array::from_fn(|i| f64::from(from[i]) + low[i]),
        std::array::from_fn(|i| f64::from(to[i]) + high[i]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(source: Source, target: Target, config: &Compound) -> Page<'_> {
        Page { source, target, config, rows: 4, columns: 26 }
    }

    fn config(pairs: &[(&str, i32)], label: &str) -> Compound {
        let mut c = Compound::new();
        for (key, value) in pairs {
            put_int(&mut c, key, *value);
        }
        put_text(&mut c, "Label", label);
        c
    }

    #[test]
    fn a_label_gets_flaps_of_its_own() {
        let c = config(&[], "Speed:");
        let page = page(Source::KineticSpeed, Target::Board, &c);
        let found = Found::Line(Some("32 RPM".into()));
        assert_eq!(page.lines(&found), ["Speed: 32 RPM"]);
        assert_eq!(page.flaps(&found).0, [["Speed: ", "32 RPM"]]);
        let (key, sections) = page.layout(&found, false, 0, 3);
        assert_eq!(key, "6_Labeled_Number");
        assert_eq!(sections.iter().map(|s| s.width / 7.0).collect::<Vec<_>>(), [7.0, max_chars(3, 0) as f32 - 7.0]);
    }

    #[test]
    fn lists_put_numbers_where_create_does() {
        let c = config(&[], "");
        let items = page(Source::ListItems, Target::Board, &c);
        let found = Found::Entries(vec![(1500, "Stone".into()), (3, "Dirt".into())]);
        assert_eq!(items.flaps(&found).0, [["1", "k ", "Stone "], ["3", " ", "Dirt "]]);
        assert_eq!(items.layout(&found, false, 0, 3).0, "ValueList_true_0");
        let c = config(&[("Format", 1)], "");
        let items = page(Source::ListItems, Target::Lectern, &c);
        assert_eq!(items.lines(&found), ["1500 Stone \n3 Dirt "]);
        let fluids = page(Source::ListFluids, Target::Sign, &c);
        assert_eq!(fluids.lines(&Found::Entries(vec![(1500, "Water".into())])), ["1500mBWater "]);
        let deaths = page(Source::DeathCount, Target::Sign, &c);
        assert_eq!(deaths.lines(&Found::Entries(vec![(2, "Steve".into())])), ["Steve 2 "]);
    }

    #[test]
    fn bars_fill_what_the_target_has() {
        let c = config(&[("Mode", 1)], "");
        let sign = Page { columns: 15, ..page(Source::FillLevel, Target::Sign, &c) };
        assert_eq!(sign.progress(0.5).unwrap(), "\u{2588}".repeat(5) + &"\u{2592}".repeat(5));
        let c = config(&[], "");
        let sign = Page { columns: 15, ..page(Source::FillLevel, Target::Sign, &c) };
        assert_eq!(sign.progress(0.5).unwrap(), "50%");
        assert_eq!(page(Source::RedstonePower, Target::Nixie, &c).progress(7.0 / 15.0).unwrap(), "7");
    }

    #[test]
    fn throughput_is_the_mean_of_the_last_ten() {
        let mut c = config(&[], "");
        received(Source::ItemThroughput, &mut c, 16, 100);
        assert_eq!(float(&c, "Rate"), None);
        received(Source::ItemThroughput, &mut c, 16, 116);
        received(Source::ItemThroughput, &mut c, 16, 124);
        assert_eq!(float(&c, "Rate"), Some(1.5));
        grow_idle(&mut c, 125);
        assert!(get(&c, "Inactive").is_none());
        // Create holds ticks against intervals here.
        grow_idle(&mut c, 126);
        assert!(get(&c, "Inactive").is_some());
    }
}
