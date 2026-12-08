use crate::state::UiViewState;
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use projectx_configuration::{SystemRunState, TradeStyle, WorkMode};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Gauge, Paragraph, Wrap};
use ratatui::Terminal;
use std::io::{stdout, Stdout};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum UiCommand {
    Start,
    Stop,
    SetMode(WorkMode),
    SetStyle(TradeStyle),
    Diagnostics,
    AdjustLot(f64),
    NaturalLanguage(String),
    ApproveLive,
    DenyLive,
    Quit,
}

pub fn run_ui(
    state_rx: Receiver<UiViewState>,
    cmd_tx: Sender<UiCommand>,
    initial: UiViewState,
) -> Result<()> {
    enable_raw_mode()?;
    let mut out = stdout();
    execute!(out, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(out);
    let mut terminal = Terminal::new(backend)?;
    let mut state = initial;
    let mut input = String::new();

    let result = ui_loop(&mut terminal, &state_rx, &cmd_tx, &mut state, &mut input);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

fn ui_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    state_rx: &Receiver<UiViewState>,
    cmd_tx: &Sender<UiCommand>,
    state: &mut UiViewState,
    input: &mut String,
) -> Result<()> {
    loop {
        while let Ok(s) = state_rx.try_recv() {
            let buf = input.clone();
            *state = s;
            state.input_buffer = buf;
        }
        state.input_buffer = input.clone();

        terminal.draw(|f| draw(f, state))?;

        if event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                // Windows CMD/Terminal often skips F-keys; also accept Repeat.
                // Ignore pure Release so we do not double-fire when enhancement is on.
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                match key.code {
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        let _ = cmd_tx.send(UiCommand::Quit);
                        break;
                    }
                    // Hotkeys work when the command line is empty (prefer letters — F-keys
                    // are unreliable in many Windows consoles / with Fn lock).
                    code if input.is_empty() && is_hotkey_start(code) => {
                        let _ = cmd_tx.send(UiCommand::Start);
                    }
                    code if input.is_empty() && is_hotkey_stop(code) => {
                        let _ = cmd_tx.send(UiCommand::Stop);
                    }
                    code if input.is_empty() && is_hotkey_analysis(code) => {
                        let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Analysis));
                    }
                    code if input.is_empty() && is_hotkey_demo(code) => {
                        let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Demo));
                    }
                    code if input.is_empty() && is_hotkey_live(code) => {
                        let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Live));
                    }
                    code if input.is_empty() && is_hotkey_scalping(code) => {
                        let _ = cmd_tx.send(UiCommand::SetStyle(TradeStyle::Scalping));
                    }
                    code if input.is_empty() && is_hotkey_longer(code) => {
                        let _ = cmd_tx.send(UiCommand::SetStyle(TradeStyle::LongerTrade));
                    }
                    code if input.is_empty() && is_hotkey_diag(code) => {
                        let _ = cmd_tx.send(UiCommand::Diagnostics);
                    }
                    code if input.is_empty() && is_hotkey_lot_up(code) => {
                        let _ = cmd_tx.send(UiCommand::AdjustLot(0.01));
                    }
                    code if input.is_empty() && is_hotkey_lot_down(code) => {
                        let _ = cmd_tx.send(UiCommand::AdjustLot(-0.01));
                    }
                    KeyCode::Char('y') | KeyCode::Char('Y')
                        if state.live_auth_pending && input.is_empty() =>
                    {
                        let _ = cmd_tx.send(UiCommand::ApproveLive);
                    }
                    KeyCode::Char('n') | KeyCode::Char('N')
                        if state.live_auth_pending && input.is_empty() =>
                    {
                        let _ = cmd_tx.send(UiCommand::DenyLive);
                    }
                    KeyCode::Enter => {
                        let text = input.trim().to_string();
                        if !text.is_empty() {
                            match dispatch_slash_command(&text, cmd_tx) {
                                SlashResult::Handled => input.clear(),
                                SlashResult::Quit => {
                                    input.clear();
                                    break;
                                }
                                SlashResult::NotCommand => {
                                    let _ = cmd_tx.send(UiCommand::NaturalLanguage(text));
                                    input.clear();
                                }
                            }
                        }
                    }
                    KeyCode::Backspace => {
                        input.pop();
                    }
                    KeyCode::Char(c) => {
                        input.push(c);
                    }
                    KeyCode::Esc => {
                        input.clear();
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn draw(f: &mut ratatui::Frame, state: &UiViewState) {
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(4),
            Constraint::Length(7),
            Constraint::Length(8),
            Constraint::Min(6),
            Constraint::Length(3),
            Constraint::Length(3),
        ])
        .split(f.area());

    let title = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" {} ", state.title),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            "  [{}]  mode={:?}  style={:?}  account={:?}",
            run_label(state.run_state),
            state.work_mode,
            state.trade_style,
            state.account_mode
        )),
    ]))
    .block(Block::default().borders(Borders::ALL));
    f.render_widget(title, root[0]);

    let controls = Paragraph::new(vec![
        Line::from("Burti (bez F):  S=START  X=STOP  A=ANALYSIS  D=DEMO  L=LIVE  K=SCALPING  T=LONGER  G=DIAG  +/-=LOT  Ctrl+C=quit"),
        Line::from("Vai ieraksti:   /start  /stop  /demo  /live  /analysis  /scalping  /longer  /diag  /lot+  /lot-   (Enter)"),
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title("Controls (F-taustiņi CMD bieži nestrādā — lieto burtus)"),
    );
    f.render_widget(controls, root[1]);

    let market = Paragraph::new(vec![
        Line::from(format!(
            "Instrument: {:<10} Price: {:<12} Lot: {:.2}",
            state.instrument, state.price, state.lot_size
        )),
        Line::from(format!(
            "Balance: {:<12} Equity: {:<12} P&L: {}",
            state.balance, state.equity, state.pnl
        )),
        Line::from(format!(
            "Position: {}   W/L: {}/{}   24h: {}/{}  PnL24h: {:.2}",
            state.active_position,
            state.win_loss.wins,
            state.win_loss.losses,
            state.win_loss.last_24h_wins,
            state.win_loss.last_24h_losses,
            state.win_loss.last_24h_pnl
        )),
        Line::from(format!(
            "Capture: {}   OCR: {}   AI: {}",
            state.capture_ms, state.ocr_accuracy, state.ai_ms
        )),
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title("Market / Stats"),
    );
    f.render_widget(market, root[2]);

    let ai = Paragraph::new(vec![
        Line::from(format!("Task: {}", state.ai_task)),
        Line::from(state.ai_analysis.clone()),
    ])
    .wrap(Wrap { trim: true })
    .block(Block::default().borders(Borders::ALL).title("AI"));
    f.render_widget(ai, root[3]);

    let mid = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(root[4]);

    let mods: Vec<Line> = state
        .modules
        .iter()
        .map(|m| {
            Line::from(format!(
                "{:<14} {:?}  {}",
                m.name,
                m.status,
                truncate(&m.detail, 40)
            ))
        })
        .collect();
    f.render_widget(
        Paragraph::new(mods).block(Block::default().borders(Borders::ALL).title("Modules")),
        mid[0],
    );

    let err_lines: Vec<Line> = if state.errors.is_empty() {
        vec![Line::from("No active errors")]
    } else {
        state
            .errors
            .iter()
            .rev()
            .take(8)
            .map(|e| Line::from(format!("{}: {}", e.code, truncate(&e.message, 60))))
            .collect()
    };
    f.render_widget(
        Paragraph::new(err_lines).block(Block::default().borders(Borders::ALL).title("Errors")),
        mid[1],
    );

    let sys = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(34),
            Constraint::Percentage(33),
            Constraint::Percentage(33),
        ])
        .split(root[5]);
    render_gauge(f, sys[0], "CPU", state.cpu_pct);
    let gpu = Paragraph::new(format!("GPU {}", state.gpu_pct))
        .block(Block::default().borders(Borders::ALL));
    f.render_widget(gpu, sys[1]);
    render_gauge(f, sys[2], "RAM", state.ram_pct);

    let prompt = if state.live_auth_pending {
        format!(
            "LIVE AUTH REQUIRED — press Y to approve / N to deny | {}",
            state.status_line
        )
    } else {
        state.status_line.clone()
    };
    let input_line = Paragraph::new(format!("> {}_", state.input_buffer))
        .block(Block::default().borders(Borders::ALL).title(prompt));
    f.render_widget(input_line, root[6]);
}

fn render_gauge(f: &mut ratatui::Frame, area: Rect, label: &str, pct: f32) {
    let g = Gauge::default()
        .block(Block::default().borders(Borders::ALL).title(label))
        .gauge_style(Style::default().fg(Color::Green))
        .percent(pct.clamp(0.0, 100.0) as u16);
    f.render_widget(g, area);
}

fn run_label(s: SystemRunState) -> &'static str {
    match s {
        SystemRunState::Stopped => "STOPPED",
        SystemRunState::Starting => "STARTING",
        SystemRunState::Running => "RUNNING",
        SystemRunState::Stopping => "STOPPING",
        SystemRunState::Faulted => "FAULTED",
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!(
            "{}…",
            s.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    }
}

fn is_hotkey_start(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(1) | KeyCode::Char('1') | KeyCode::Char('s') | KeyCode::Char('S')
    )
}
fn is_hotkey_stop(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(2) | KeyCode::Char('2') | KeyCode::Char('x') | KeyCode::Char('X')
    )
}
fn is_hotkey_analysis(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(3) | KeyCode::Char('3') | KeyCode::Char('a') | KeyCode::Char('A')
    )
}
fn is_hotkey_demo(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(4) | KeyCode::Char('4') | KeyCode::Char('d') | KeyCode::Char('D')
    )
}
fn is_hotkey_live(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(5) | KeyCode::Char('5') | KeyCode::Char('l') | KeyCode::Char('L')
    )
}
fn is_hotkey_scalping(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(6) | KeyCode::Char('6') | KeyCode::Char('k') | KeyCode::Char('K')
    )
}
fn is_hotkey_longer(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(7) | KeyCode::Char('7') | KeyCode::Char('t') | KeyCode::Char('T')
    )
}
fn is_hotkey_diag(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(8) | KeyCode::Char('8') | KeyCode::Char('g') | KeyCode::Char('G')
    )
}
fn is_hotkey_lot_up(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(9) | KeyCode::Char('9') | KeyCode::Char('+') | KeyCode::Char('=')
    )
}
fn is_hotkey_lot_down(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::F(10) | KeyCode::Char('0') | KeyCode::Char('-')
    )
}

enum SlashResult {
    Handled,
    Quit,
    NotCommand,
}

/// Slash commands for Windows consoles where F-keys are unreliable.
fn dispatch_slash_command(text: &str, cmd_tx: &Sender<UiCommand>) -> SlashResult {
    let lower = text.trim().to_ascii_lowercase();
    // Accept both `/start` and bare `start` when typed as the whole line.
    let cmd = lower.strip_prefix('/').unwrap_or(lower.as_str());
    match cmd {
        "start" | "run" => {
            let _ = cmd_tx.send(UiCommand::Start);
            SlashResult::Handled
        }
        "stop" | "halt" => {
            let _ = cmd_tx.send(UiCommand::Stop);
            SlashResult::Handled
        }
        "analysis" | "analyze" => {
            let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Analysis));
            SlashResult::Handled
        }
        "demo" => {
            let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Demo));
            SlashResult::Handled
        }
        "live" => {
            let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Live));
            SlashResult::Handled
        }
        "scalping" | "scalp" => {
            let _ = cmd_tx.send(UiCommand::SetStyle(TradeStyle::Scalping));
            SlashResult::Handled
        }
        "longer" | "long" => {
            let _ = cmd_tx.send(UiCommand::SetStyle(TradeStyle::LongerTrade));
            SlashResult::Handled
        }
        "diag" | "diagnostics" | "test" => {
            let _ = cmd_tx.send(UiCommand::Diagnostics);
            SlashResult::Handled
        }
        "lot+" | "lotup" => {
            let _ = cmd_tx.send(UiCommand::AdjustLot(0.01));
            SlashResult::Handled
        }
        "lot-" | "lotdown" => {
            let _ = cmd_tx.send(UiCommand::AdjustLot(-0.01));
            SlashResult::Handled
        }
        "workspace" | "capital" | "open" => {
            // CORE also auto-opens workspace on START; this is an explicit ask.
            let _ = cmd_tx.send(UiCommand::NaturalLanguage(
                "open capital.com workspace".into(),
            ));
            SlashResult::Handled
        }
        "quit" | "exit" => {
            let _ = cmd_tx.send(UiCommand::Quit);
            SlashResult::Quit
        }
        _ => SlashResult::NotCommand,
    }
}
