use std::io;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Gauge, List, ListItem, Paragraph},
};
use sts_simulator::{Action, GameState, Key, MapNodeKind, Screen};

mod model_eval;

struct App {
    state: GameState,
    actions: Vec<Action>,
    selected: usize,
    log: Vec<String>,
    /// Which screen in the stack to display (0 = bottom, len-1 = top)
    view_screen: usize,
    evaluator: Option<model_eval::ModelEvaluator>,
    /// The network's value of each action's resulting state (one step, no search).
    action_values: Vec<model_eval::Evaluation>,
    search_config: model_eval::SearchConfig,
    /// The search's stats per action (None: the search never tried it, or no search).
    search_stats: Vec<Option<model_eval::SearchStat>>,
    /// The search in progress for the current state, if any; advanced a chunk
    /// at a time between redraws so its progress can be shown.
    search_job: Option<model_eval::SearchJob>,
    /// The cursor was moved while the current search ran: keep it on the same
    /// action when the finished search re-sorts the list.
    cursor_moved: bool,
    /// Searches run so far; seeds each search's determinizations.
    num_searches: u64,
}

impl App {
    fn new(
        model_path: Option<&str>, seed: u64, final_act: u8, boss_hp_scale: f32,
        search_config: model_eval::SearchConfig,
    ) -> Self {
        let mut state = make_initial_state(seed, final_act);
        state.boss_hp_scales = [boss_hp_scale; 4];
        let actions = state.available_actions();
        let view_screen = state.screen.len().saturating_sub(1);

        let evaluator = model_path.map(|path| {
            eprintln!("Loading model from {}...", path);
            model_eval::ModelEvaluator::load(path).expect("Failed to load model")
        });

        let mut log = vec![format!(
            "Run started. Seed {}. Final act {}. Boss HP scale {}.",
            seed, final_act, boss_hp_scale
        )];
        if let Some(e) = &evaluator {
            let search = if e.value_head != "outcome" || search_config.iterations == 0 {
                "no search".to_string()
            } else if search_config.use_priors && e.policy_head {
                format!("PUCT with the policy prior, {} iterations", search_config.iterations)
            } else {
                format!("UCB search, {} iterations", search_config.iterations)
            };
            log.push(format!("Model on {}; {}.", e.device, search));
        }

        let mut app = App {
            state,
            actions,
            selected: 0,
            log,
            view_screen,
            evaluator,
            action_values: vec![],
            search_config,
            search_stats: vec![],
            search_job: None,
            cursor_moved: false,
            num_searches: 0,
        };
        app.update_action_values();
        app
    }

    fn update_action_values(&mut self) {
        self.action_values = if let Some(eval) = &self.evaluator {
            let mut states: Vec<GameState> = Vec::with_capacity(self.actions.len());
            for action in &self.actions {
                let mut s = self.state.clone();
                s.apply(action);
                states.push(s);
            }
            if states.is_empty() {
                vec![]
            } else {
                eval.evaluate_batch(&states)
            }
        } else {
            vec![]
        };
        self.search_stats = vec![];
        self.cursor_moved = false;
        self.search_job = self.start_search();
        if self.search_job.is_none() {
            self.sort_actions_by_value();
        }
    }

    /// Start the self-play search from the current state. None if there's no
    /// search (no model, gaussian head, 0 iterations, or nothing to decide).
    fn start_search(&mut self) -> Option<model_eval::SearchJob> {
        let eval = self.evaluator.as_ref()?;
        if self.actions.len() < 2 {
            return None;
        }
        self.num_searches += 1;
        eval.start_search(&self.state, self.search_config, self.num_searches)
    }

    /// Run the next chunk of the search in progress. When it finishes, match
    /// its stats to `self.actions` and sort them.
    fn advance_search(&mut self) {
        const CHUNK: usize = 10;
        let (Some(eval), Some(job)) = (&self.evaluator, &mut self.search_job) else { return };
        eval.advance(job, CHUNK);
        if !job.is_done() {
            return;
        }
        let stats = job.stats();
        self.search_job = None;
        self.search_stats = self
            .actions
            .iter()
            .map(|a| stats.iter().find(|(sa, _)| sa == a).map(|(_, s)| *s))
            .collect();
        // If the user moved the cursor during the search, keep it on that action so a
        // key read right after the re-sort acts on what was highlighted; otherwise
        // the cursor goes to the best action.
        let keep = self.cursor_moved.then(|| self.actions.get(self.selected).cloned()).flatten();
        self.sort_actions_by_value();
        if let Some(i) = keep.and_then(|a| self.actions.iter().position(|b| *b == a)) {
            self.selected = i;
        }
    }

    /// Best action first. With a search, by visits (how self-play picks its
    /// move), ties broken by the network's value; otherwise by the network's
    /// value: utility for the outcome head, predicted mean for the gaussian
    /// head. The cursor starts on the best action.
    fn sort_actions_by_value(&mut self) {
        if self.action_values.len() != self.actions.len() {
            return;
        }
        // No search: stats stay empty (the labels then show the network alone).
        let searched = self.search_stats.len() == self.actions.len();
        let stats: Vec<Option<model_eval::SearchStat>> = if searched {
            self.search_stats.drain(..).collect()
        } else {
            vec![None; self.actions.len()]
        };
        let mut rows: Vec<(Action, model_eval::Evaluation, Option<model_eval::SearchStat>)> = self
            .actions
            .drain(..)
            .zip(self.action_values.drain(..))
            .zip(stats)
            .map(|((a, e), s)| (a, e, s))
            .collect();
        rows.sort_by(|a, b| {
            let visits = |s: &Option<model_eval::SearchStat>| s.map_or(0, |s| s.visits);
            visits(&b.2).cmp(&visits(&a.2)).then(b.1.value.total_cmp(&a.1.value))
        });
        self.search_stats.clear();
        for (a, e, s) in rows {
            self.actions.push(a);
            self.action_values.push(e);
            if searched {
                self.search_stats.push(s);
            }
        }
        self.selected = 0;
    }

    fn select_action(&mut self) {
        if self.actions.is_empty() {
            return;
        }
        let action = self.actions[self.selected].clone();
        self.log
            .push(format!("> {}", format_action(&action, &self.state)));
        self.state.apply(&action);

        // If we've popped back to Complete with only the map underneath,
        // pop Complete to reveal the Map screen (with updated available_nodes)
        if matches!(self.state.current_screen(), Screen::Complete) && self.state.screen.len() > 1 {
            self.state.pop_screen();
        }

        self.actions = self.state.available_actions();
        self.selected = 0;
        self.view_screen = self.state.screen.len().saturating_sub(1);
        self.update_action_values();
    }
}

fn make_initial_state(seed: u64, final_act: u8) -> GameState {
    GameState::new_ironclad_game_with_final_act(seed, final_act)
        .expect("validated final_act")
}

fn parse_arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let model_path = parse_arg(&args, "--model");
    let seed: u64 = parse_arg(&args, "--seed")
        .and_then(|s| s.parse().ok())
        .unwrap_or(42);
    let final_act: u8 = match parse_arg(&args, "--final-act") {
        None => 1,
        Some(s) => match s.parse() {
            Ok(v) if (1..=4).contains(&v) => v,
            _ => {
                eprintln!("--final-act must be an integer in 1..=4, got {s:?}");
                std::process::exit(2);
            }
        },
    };
    // Multiplier on boss-fight monster HP, as in curriculum training (1.0 = real game).
    let boss_hp_scale: f32 = match parse_arg(&args, "--boss-hp-scale") {
        None => 1.0,
        Some(s) => match s.parse() {
            Ok(v) if v > 0.0 => v,
            _ => {
                eprintln!("--boss-hp-scale must be a positive number, got {s:?}");
                std::process::exit(2);
            }
        },
    };

    // The self-play search (outcome-head models). Defaults match training's
    // --iterations-per-step and --exploration-constant; --search-iterations 0
    // shows the network alone.
    let arg_or = |flag: &str, default: &str| -> String {
        parse_arg(&args, flag).unwrap_or_else(|| default.to_string())
    };
    let search_config = model_eval::SearchConfig {
        iterations: arg_or("--search-iterations", "100").parse().unwrap_or_else(|_| {
            eprintln!("--search-iterations must be a non-negative integer");
            std::process::exit(2);
        }),
        num_roots: match arg_or("--search-roots", "1").parse() {
            Ok(n) if n > 0 => n,
            _ => {
                eprintln!("--search-roots must be a positive integer");
                std::process::exit(2);
            }
        },
        exploration_constant: arg_or("--exploration-constant", "1.41").parse().unwrap_or_else(|_| {
            eprintln!("--exploration-constant must be a number");
            std::process::exit(2);
        }),
        // PUCT over the policy head's priors when the checkpoint has one.
        use_priors: !args.iter().any(|a| a == "--no-policy-prior"),
        fpu_reduction: arg_or("--fpu-reduction", "0.1").parse().unwrap_or_else(|_| {
            eprintln!("--fpu-reduction must be a number");
            std::process::exit(2);
        }),
    };

    // Load the model (and print its progress) before switching to the
    // alternate screen, so nothing is written underneath the TUI.
    let app = App::new(model_path.as_deref(), seed, final_act, boss_hp_scale, search_config);
    let mut terminal = ratatui::init();
    let result = run(&mut terminal, app);
    ratatui::restore();
    result
}

fn run(terminal: &mut DefaultTerminal, mut app: App) -> io::Result<()> {
    loop {
        terminal.draw(|frame| draw(frame, &app))?;

        // While a search runs, handle every key already waiting, then advance
        // the search one chunk. Keys act on the list as it was drawn when they
        // were pressed, before the chunk that finishes the search re-sorts it.
        if app.search_job.is_some() {
            while event::poll(Duration::ZERO)? {
                if handle_event(&mut app, event::read()?) {
                    return Ok(());
                }
            }
            if app.search_job.is_some() {
                app.advance_search();
            }
            continue;
        }

        if handle_event(&mut app, event::read()?) {
            return Ok(());
        }
    }
}

/// Apply one terminal event to the app. Returns true to quit.
fn handle_event(app: &mut App, event: Event) -> bool {
    let Event::Key(key) = event else { return false };
    if key.kind != KeyEventKind::Press {
        return false;
    }
    match key.code {
        KeyCode::Char('q') => return true,
        KeyCode::Up | KeyCode::Char('k') => {
            if app.selected > 0 {
                app.selected -= 1;
                app.cursor_moved = true;
            }
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if app.selected + 1 < app.actions.len() {
                app.selected += 1;
                app.cursor_moved = true;
            }
        }
        KeyCode::Tab => {
            if !app.state.screen.is_empty() {
                app.view_screen = (app.view_screen + 1) % app.state.screen.len();
            }
        }
        KeyCode::BackTab => {
            if !app.state.screen.is_empty() {
                app.view_screen = if app.view_screen == 0 {
                    app.state.screen.len() - 1
                } else {
                    app.view_screen - 1
                };
            }
        }
        KeyCode::Enter => app.select_action(),
        _ => {}
    }
    false
}

fn draw(frame: &mut Frame, app: &App) {
    let outer =
        Layout::vertical([Constraint::Min(5), Constraint::Length(12)]).split(frame.area());

    let top = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(outer[0]);

    // Left column: game state above, cards (deck, or piles in combat) below
    let left = Layout::vertical([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(top[0]);
    let status = build_status(&app.state, app.view_screen);
    let status_block = Paragraph::new(status)
        .wrap(ratatui::widgets::Wrap { trim: false })
        .block(Block::default().borders(Borders::ALL).title("Game State (Tab to switch)"));
    frame.render_widget(status_block, left[0]);

    let (cards_title, cards) = build_cards(&app.state);
    let cards_block = Paragraph::new(cards)
        .wrap(ratatui::widgets::Wrap { trim: false })
        .block(Block::default().borders(Borders::ALL).title(cards_title));
    frame.render_widget(cards_block, left[1]);

    // Right panel: actions
    let items: Vec<ListItem> = app
        .actions
        .iter()
        .enumerate()
        .map(|(i, action)| {
            let style = if i == app.selected {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let prefix = if i == app.selected { "▸ " } else { "  " };
            let action_str = format_action(action, &app.state);

            let value_head = app.evaluator.as_ref().map(|e| e.value_head.as_str());
            let label = if let Some(e) = app.action_values.get(i) {
                if value_head == Some("outcome") {
                    // Fixed-width columns before the action, so long action
                    // names don't push the numbers off screen (header in the title).
                    let search = if app.search_stats.is_empty() {
                        String::new()
                    } else {
                        match app.search_stats[i] {
                            Some(s) => format!("{:>5} {:.2} │ ", s.visits, s.value),
                            None => format!("{:>5} {:>4} │ ", 0, "-"),
                        }
                    };
                    let fight = match e.fight {
                        Some((win, hp)) => format!("{:>3.0}% {:>4.1}", win * 100.0, hp),
                        None => format!("{:>4} {:>4}", "", ""),
                    };
                    format!("{}{}{:.2} {:>3.0}% │ {} │ {}",
                            prefix, search, e.value, e.aux * 100.0, fight, action_str)
                } else {
                    // (mean, log_var)
                    let std = (e.aux / 2.0).exp();
                    format!("{}{} [{:.2} ± {:.2}]", prefix, action_str, e.value, std)
                }
            } else {
                format!("{}{}", prefix, action_str)
            };

            ListItem::new(label).style(style)
        })
        .collect();

    // Column header for the outcome-head labels.
    let outcome = app.evaluator.as_ref().is_some_and(|e| e.value_head == "outcome");
    let title = match (outcome, app.search_stats.is_empty()) {
        (false, _) => "Actions".to_string(),
        (true, true) => "Actions: net U, run win │ fight win, end HP".to_string(),
        (true, false) => format!(
            "Actions: search visits, U ({}×{}) │ net U, run win │ fight win, end HP",
            app.search_config.iterations, app.search_config.num_roots),
    };
    let actions_list =
        List::new(items).block(Block::default().borders(Borders::ALL).title(title));
    if let Some(job) = &app.search_job {
        let (done, total) = job.progress();
        let right = Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).split(top[1]);
        let gauge = Gauge::default()
            .block(Block::default().borders(Borders::ALL).title("Searching"))
            .gauge_style(Style::default().fg(Color::Cyan))
            .ratio(done as f64 / total.max(1) as f64)
            .label(format!("{done}/{total} iterations"));
        frame.render_widget(gauge, right[0]);
        frame.render_widget(actions_list, right[1]);
    } else {
        frame.render_widget(actions_list, top[1]);
    }

    // Bottom panel: log
    let log_items: Vec<ListItem> = app
        .log
        .iter()
        .rev()
        .take(10)
        .rev()
        .map(|s| ListItem::new(s.as_str()))
        .collect();
    let log_list = List::new(log_items).block(Block::default().borders(Borders::ALL).title("Log"));
    frame.render_widget(log_list, outer[1]);
}

fn build_status(state: &GameState, view_screen: usize) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(vec![
            Span::raw("HP: "),
            Span::styled(
                format!("{}/{}", state.hp, state.max_hp),
                Style::default().fg(Color::Red),
            ),
            Span::raw(format!(
                "  Gold: {}  Floor: {}  Act: {}/{}",
                state.gold, state.floor, state.act, state.final_act
            )),
        ]),
        Line::from(format!(
            "Relics: {}",
            state.relics.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join(", ")
        )),
        Line::from(""),
    ];
    let keys: Vec<String> = Key::ALL.into_iter().filter(|&k| state.keys.has(k)).map(|k| format!("{k:?}")).collect();
    if !keys.is_empty() {
        lines.insert(2, Line::from(format!("Keys: {}", keys.join(", "))));
    }

    // Screen stack indicator
    let stack_line: Vec<Span> = state.screen.iter().enumerate().map(|(i, s)| {
        let name = format_screen_name(s);
        if i == view_screen {
            Span::styled(format!("[{}]", name), Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD))
        } else {
            Span::styled(format!(" {} ", name), Style::default().fg(Color::DarkGray))
        }
    }).collect();
    lines.push(Line::from(stack_line));
    lines.push(Line::from(""));

    // Show details for the viewed screen
    let viewed = state.screen.get(view_screen);
    if let Some(Screen::Map { current_node, .. }) = viewed {
        // Map visualization
        if let Some(map) = &state.map {
            let current = *current_node;
            let rows = map.rows();
            for row in (0..rows).rev() {
                let mut row_str = format!("{:>2} ", row);
                for col in 0..7 {
                    let idx = row * 7 + col;
                    let node = &map.nodes[idx];
                    let ch = match node.kind {
                        // The elite with the Emerald Key
                        MapNodeKind::Elite if map.emerald_node == Some(idx) => 'É',
                        MapNodeKind::Monster => 'M',
                        MapNodeKind::Elite => 'E',
                        MapNodeKind::Boss => 'B',
                        MapNodeKind::Rest => 'R',
                        MapNodeKind::Shop => '$',
                        MapNodeKind::Event => '?',
                        MapNodeKind::Treasure => 'T',
                        MapNodeKind::Unknown => '.',
                    };
                    if idx == current {
                        row_str.push_str(&format!("[{}]", ch));
                    } else {
                        row_str.push_str(&format!(" {} ", ch));
                    }
                }
                lines.push(Line::from(row_str));
            }
        }
    } else if let Some(combat) = find_combat(&state.screen) {
        if let Screen::Combat {
            monsters,
            turn_order,
            hand,
            draw_pile,
            discard_pile,
            exhaust_pile,
            player_block,
            player_energy,
            player_powers,
            turn,
            die_roll,
            die_locked,
            ..
        } = combat
        {
            lines.push(Line::from(vec![
                Span::raw("Energy: "),
                Span::styled(
                    format!("{}", player_energy),
                    Style::default().fg(Color::Yellow),
                ),
                Span::raw(format!("  Block: {}", player_block)),
                Span::raw(format!("  Turn: {}", turn)),
                Span::raw(format!(
                    "  Die: {}{}",
                    die_roll
                        .map(|d| d.to_string())
                        .unwrap_or_else(|| "-".into()),
                    if !*die_locked { " (unlocked)" } else { "" },
                )),
            ]));

            if !player_powers.is_empty() {
                let powers_str: Vec<String> = player_powers
                    .iter()
                    .map(|p| format!("{}({})", p.id, p.amount))
                    .collect();
                lines.push(Line::from(format!("Powers: {}", powers_str.join(", "))));
            }

            lines.push(Line::from(""));

            // Monsters (listed in turn order; #mi is the storage index matching "→ #i" actions)
            for mi in sts_simulator::monster_turn_order(monsters, turn_order) {
                let m = &monsters[mi];
                // Show half-dead monsters (e.g. Slime Boss waiting to split) too.
                if !matches!(m.state, sts_simulator::MonsterState::Alive | sts_simulator::MonsterState::HalfDead) {
                    continue;
                }
                let mut parts: Vec<Span> = vec![
                    Span::styled(
                        // Index matches the "→ #i" in targeted actions.
                        format!("#{} {}", mi, m.name),
                        Style::default().fg(Color::Magenta),
                    ),
                    Span::raw("  "),
                    Span::styled(
                        format!("{}/{}", m.hp, m.max_hp),
                        Style::default().fg(Color::Red),
                    ),
                ];
                if m.block > 0 {
                    parts.push(Span::styled(
                        format!(" [{}]", m.block),
                        Style::default().fg(Color::Blue),
                    ));
                }
                parts.push(Span::raw(format!("  {}", format_intent(m))));
                if !m.powers.is_empty() {
                    let mp: Vec<String> = m
                        .powers
                        .iter()
                        .map(|p| format!("{}({})", p.id, p.amount))
                        .collect();
                    parts.push(Span::raw(format!("  [{}]", mp.join(", "))));
                }
                lines.push(Line::from(parts));
            }

            lines.push(Line::from(""));

            // Hand
            let hand_str: Vec<String> = hand
                .iter()
                .map(|hc| {
                    let c = &hc.card;
                    let cost = if c.cost >= 0 {
                        format!("({})", c.cost)
                    } else {
                        "".into()
                    };
                    format!(
                        "{}{}{}",
                        c.name,
                        if c.upgraded { "+" } else { "" },
                        cost
                    )
                })
                .collect();
            lines.push(Line::from(format!("Hand: {}", hand_str.join(", "))));

            // Pile counts
            lines.push(Line::from(format!(
                "Draw: {}  Discard: {}  Exhaust: {}",
                draw_pile.len(),
                discard_pile.len(),
                exhaust_pile.len()
            )));
        }
    } else {
        // Non-combat: show potions (relics are in the header; the deck is in the Cards pane)
        let potions: Vec<String> = state
            .potions
            .iter()
            .map(|p| match p {
                Some(pot) => pot.id.clone(),
                None => "empty".into(),
            })
            .collect();

        lines.push(Line::from(format!("Potions: [{}]", potions.join(", "))));
    }

    lines
}

/// The Cards pane: the deck, or the combat piles when a fight is on the stack.
/// Piles are grouped and sorted, so the draw pile doesn't reveal its order.
fn build_cards(state: &GameState) -> (String, Vec<Line<'static>>) {
    let header = |name: &str, n: usize| {
        Line::from(Span::styled(
            format!("{} ({})", name, n),
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ))
    };
    if let Some(Screen::Combat { draw_pile, discard_pile, exhaust_pile, .. }) = find_combat(&state.screen) {
        let mut lines = Vec::new();
        for (name, pile) in [("Draw", draw_pile), ("Discard", discard_pile), ("Exhaust", exhaust_pile)] {
            lines.push(header(name, pile.len()));
            lines.push(Line::from(format_card_counts(pile)));
        }
        lines.push(header("Deck", state.deck.len()));
        lines.push(Line::from(format_card_counts(&state.deck)));
        ("Cards: piles (Draw sorted, not in order)".to_string(), lines)
    } else {
        let lines = vec![Line::from(format_card_counts(&state.deck))];
        (format!("Cards: deck ({})", state.deck.len()), lines)
    }
}

/// Cards grouped by name and upgrade, sorted: "3× BGStrike_R, BGBash+".
fn format_card_counts(cards: &[sts_simulator::Card]) -> String {
    if cards.is_empty() {
        return "-".to_string();
    }
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for c in cards {
        let label = if c.upgraded { format!("{}+", c.name) } else { c.name.clone() };
        *counts.entry(label).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(label, n)| if n > 1 { format!("{}× {}", n, label) } else { label })
        .collect::<Vec<_>>()
        .join(", ")
}

fn find_combat(stack: &[Screen]) -> Option<&Screen> {
    stack
        .iter()
        .rev()
        .find(|s| matches!(s, Screen::Combat { .. }))
}

fn format_screen_name(screen: &Screen) -> String {
    match screen {
        Screen::Neow { .. } => "Neow's Blessing".into(),
        Screen::QuickStart { act: 0, .. } => "Neow: Start or Quick Start".into(),
        Screen::QuickStart { act, .. } => format!("Quick Start to Act {act}"),
        Screen::Map { .. } => "Map".into(),
        Screen::Combat { encounter, .. } => format!("Combat ({})", encounter),
        Screen::Event { event_name, .. } => format!("Event: {}", event_name),
        Screen::Rest { .. } => "Rest Site".into(),
        Screen::Shop { .. } => "Shop".into(),
        Screen::ShopRoom => "Shop Room".into(),
        Screen::Treasure => "Treasure".into(),
        Screen::CardReward { cards, .. } => format!("Card Reward ({} cards)", cards.len()),
        Screen::CombatRewards { rewards, .. } => format!("Combat Rewards ({} items)", rewards.len()),
        Screen::BossRelic { relics, cards } => {
            format!("Boss Relic ({} relics, {} cards)", relics.len(), cards.len())
        }
        Screen::Grid { purpose, cards, skippable, remaining, .. } => {
            let opt = if *skippable { ", optional" } else { "" };
            let rem = if *remaining > 1 { format!(", {} left", remaining) } else { String::new() };
            format!("Select card to {} ({} cards{}{})", purpose, cards.len(), rem, opt)
        }
        Screen::HandSelect { cards, .. } => format!("Select from hand ({} cards)", cards.len()),
        Screen::DiscardSelect { cards, .. } => {
            format!("Select from discard ({} cards)", cards.len())
        }
        Screen::ExhaustSelect { cards, .. } => {
            format!("Select from exhaust ({} cards)", cards.len())
        }
        Screen::ScrySelect { cards, .. } => {
            format!("Scry: discard or proceed ({} cards)", cards.len())
        }
        Screen::TargetSelect { reason, .. } => {
            let reason_str = match reason {
                sts_simulator::TargetReason::Card(c) => c.name.clone(),
                sts_simulator::TargetReason::Power(p) => p.id.clone(),
                sts_simulator::TargetReason::Relic(r) => r.clone(),
                sts_simulator::TargetReason::Pending => "...".into(),
            };
            format!("Select target ({})", reason_str)
        }
        Screen::ChoiceSelect { choices, .. } => format!("Choose ({} options)", choices.len()),
        Screen::XCostSelect { max_energy, .. } => format!("Choose X (max {})", max_energy),
        Screen::AutoPlaySelect { order, .. } => format!("Auto-play: choose which card goes {}", match order.len() {
            0 => "first",
            _ => "next",
        }),
        Screen::CustomScreen { screen_enum, .. } => format!("Custom: {}", screen_enum),
        Screen::GameOver { victory: true } => "Victory!".into(),
        Screen::GameOver { victory: false } => "Defeated".into(),
        Screen::Complete => "Complete".into(),
        Screen::MainMenu => "Main Menu".into(),
        Screen::Error { message } => format!("Error: {}", message),
        Screen::Unknown { raw_screen_type } => format!("Unknown: {}", raw_screen_type),
    }
}

fn format_intent(m: &sts_simulator::Monster) -> String {
    match m.intent.as_str() {
        "ATTACK" => {
            let dmg = m.damage.unwrap_or(0);
            if m.hits > 1 {
                format!("ATK {}x{}", dmg, m.hits)
            } else {
                format!("ATK {}", dmg)
            }
        }
        "ATTACK_DEFEND" => {
            let dmg = m.damage.unwrap_or(0);
            format!("ATK {} + BLK", dmg)
        }
        "DEFEND" => "BLK".into(),
        "BUFF" => "BUFF".into(),
        "DEBUFF" => "DEBUFF".into(),
        "ATTACK_BUFF" => {
            let dmg = m.damage.unwrap_or(0);
            format!("ATK {} + BUFF", dmg)
        }
        "ATTACK_DEBUFF" => {
            let dmg = m.damage.unwrap_or(0);
            format!("ATK {} + DEBUFF", dmg)
        }
        "DEFEND_BUFF" => "BLK + BUFF".into(),
        "UNKNOWN" => "???".into(),
        other => other.into(),
    }
}

fn format_action(action: &Action, state: &GameState) -> String {
    match action {
        Action::TravelTo { kind, label, .. } => format!("Travel to {:?} ({})", kind, label),
        Action::PickNeowBlessing { label, .. } => format!("Neow: {}", label),
        Action::PickQuickStartOption { label, .. } => format!("Neow: {}", label),
        Action::PickEventOption { label, .. } => format!("Event: {}", label),
        Action::TakeCard { card, .. } => {
            format!(
                "Take {}{}",
                card.name,
                if card.upgraded { "+" } else { "" }
            )
        }
        Action::SkipCardReward => "Skip card reward".into(),
        Action::TakeRewardCard { card, reward_index, .. } => {
            format!(
                "Take {}{} (reward {})",
                card.name,
                if card.upgraded { "+" } else { "" },
                reward_index
            )
        }
        Action::TakeReward { choice_index, .. } => {
            if let Screen::CombatRewards { rewards, .. } = state.current_screen() {
                let idx = *choice_index as usize;
                if idx < rewards.len() {
                    let r = &rewards[idx];
                    let text = match r.reward_type.as_str() {
                        "GOLD" => format!("Take {} gold", r.gold.unwrap_or(0)),
                        "POTION" => format!(
                            "Take potion: {}",
                            r.potion.as_ref().map_or("?", |p| &p.name)
                        ),
                        "RELIC" => format!(
                            "Take relic: {}",
                            r.relic.as_ref().map_or("?", |r| &r.name)
                        ),
                        "CARD" => "Open card reward".into(),
                        "UPGRADED_CARD" => "Open upgraded card reward".into(),
                        "RARE_CARD" => "Open rare card reward".into(),
                        "UPGRADE_CARD" => "Upgrade a card".into(),
                        other => match Key::from_reward_type(other) {
                            Some(key) => format!("Take the {key:?} Key"),
                            None => format!("Take {}", other),
                        },
                    };
                    let note = if r.link_group.is_some() { " (removes its alternative)" } else { "" };
                    return text + note;
                }
            }
            format!("Take reward {}", choice_index)
        }
        Action::PickBossRelic { choice_index, .. } => {
            if let Screen::BossRelic { relics, .. } = state.current_screen() {
                let idx = *choice_index as usize;
                if idx < relics.len() {
                    return format!("Pick {}", relics[idx].name);
                }
            }
            format!("Pick boss relic {}", choice_index)
        }
        Action::SkipBossRelic => "Skip boss relic".into(),
        Action::BuyCard { card, price, .. } => format!("Buy {} ({}g)", card.name, price),
        Action::BuyRelic { relic, price, .. } => format!("Buy {} ({}g)", relic, price),
        Action::BuyPotion { potion, price, .. } => format!("Buy {} ({}g)", potion, price),
        Action::Purge { price, .. } => format!("Purge ({}g)", price),
        Action::LeaveShop => "Leave shop".into(),
        Action::Rest { .. } => "Rest (heal)".into(),
        Action::Smith { .. } => "Smith (upgrade)".into(),
        Action::Recall { .. } => "Recall (Ruby Key)".into(),
        Action::OpenChest { .. } => "Open chest".into(),
        Action::PickGridCard { card, .. } => {
            format!(
                "Select {}{}",
                card.name,
                if card.upgraded { "+" } else { "" }
            )
        }
        Action::PickHandCard { card, .. } => format!("Pick {}", card.name),
        Action::PickChoice { label, .. } => label.clone(),
        Action::PickDiscard { card, .. } => format!("Discard {}", card.name),
        Action::PickExhaust { card, .. } => format!("Exhaust {}", card.name),
        Action::PickTarget {
            target_name,
            target_index,
            reason,
        } => {
            let reason_str = match reason {
                sts_simulator::TargetReason::Card(c) => c.name.clone(),
                sts_simulator::TargetReason::Power(p) => p.id.clone(),
                sts_simulator::TargetReason::Relic(r) => r.clone(),
                sts_simulator::TargetReason::Pending => "?".into(),
            };
            format!("Target #{} {} ({})", target_index, target_name, reason_str)
        }
        Action::PickAutoPlay { card, .. } => format!("Auto-play {}", card.name),
        Action::PickCustomScreenOption { label, .. } => label.clone(),
        Action::PlayCard {
            card, target_name, target_index, ..
        } => {
            let suffix = if card.upgraded { "+" } else { "" };
            match (target_index, target_name) {
                (Some(i), Some(name)) => format!("Play {}{} → #{} {}", card.name, suffix, i, name),
                (Some(i), None) => format!("Play {}{} → #{}", card.name, suffix, i),
                (None, _) => format!("Play {}{}", card.name, suffix),
            }
        }
        Action::EndTurn => "End Turn".into(),
        Action::DiscardPotion { slot } => {
            let idx = *slot as usize;
            if idx < state.potions.len() {
                if let Some(p) = &state.potions[idx] {
                    return format!("Discard {}", p.name);
                }
            }
            format!("Discard potion slot {}", slot)
        }
        Action::UsePotion { label, .. } => format!("Use {}", label),
        Action::UseRelic { relic_id, .. } => format!("Use relic: {}", relic_id),
        Action::UsePower { power_id, .. } => format!("Use power: {}", power_id),
        Action::LockInDie { roll } => format!("Lock in die: {}", roll),
        Action::Proceed => "Proceed".into(),
        Action::Skip => "Skip".into(),
    }
}
