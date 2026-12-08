use crate::state::UiViewState;
use anyhow::Result;
use crossterm::event::{
    self, Event, KeyCode, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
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
    // Helps Windows Terminal / modern consoles deliver F-keys and distinct Press events.
    let _ = execute!(
        out,
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
        )
    );
    let backend = CrosstermBackend::new(out);
    let mut terminal = Terminal::new(backend)?;
    let mut state = initial;
    let mut input = String::new();
    let mut last_feedback = String::from("Press S to START (or type /start + Enter)");

    let result = ui_loop(
        &mut terminal,
        &state_rx,
        &cmd_tx,
        &mut state,
        &mut input,
        &mut last_feedback,
    );

    let _ = execute!(terminal.backend_mut(), PopKeyboardEnhancementFlags);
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
    last_feedback: &mut String,
) -> Result<()> {
    loop {
        while let Ok(s) = state_rx.try_recv() {
            let buf = input.clone();
            *state = s;
            state.input_buffer = buf;
        }
        state.input_buffer = input.clone();

        terminal.draw(|f| draw(f, state, last_feedback))?;

        if event::poll(Duration::from_millis(80))? {
            match event::read()? {
                Event::Key(key) => {
                    // Ignore key-up only. Accept Press + Repeat (Windows often repeats).
                    if key.kind == KeyEventKind::Release {
                        continue;
                    }
                    if handle_key(key.code, key.modifiers, state, input, cmd_tx, last_feedback)? {
                        break;
                    }
                }
                Event::Resize(_, _) => {
                    // Force redraw next loop.
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn handle_key(
    code: KeyCode,
    modifiers: KeyModifiers,
    state: &UiViewState,
    input: &mut String,
    cmd_tx: &Sender<UiCommand>,
    last_feedback: &mut String,
) -> Result<bool> {
    if matches!(code, KeyCode::Char('c') | KeyCode::Char('C'))
        && modifiers.contains(KeyModifiers::CONTROL)
    {
        let _ = cmd_tx.send(UiCommand::Quit);
        *last_feedback = "Quit requested".into();
        return Ok(true);
    }

    // Global letter hotkeys always win over the text buffer (Windows users type into
    // the line by accident; Esc clears, but S/X must still work).
    if let Some((cmd, msg)) = map_hotkey(code, state.live_auth_pending) {
        let _ = cmd_tx.send(cmd);
        input.clear();
        *last_feedback = msg.into();
        return Ok(false);
    }

    match code {
        KeyCode::Enter => {
            let text = input.trim().to_string();
            if !text.is_empty() {
                match dispatch_slash_command(&text, cmd_tx) {
                    SlashResult::Handled(msg) => {
                        *last_feedback = msg;
                        input.clear();
                    }
                    SlashResult::Quit => {
                        input.clear();
                        *last_feedback = "Quit".into();
                        return Ok(true);
                    }
                    SlashResult::NotCommand => {
                        let _ = cmd_tx.send(UiCommand::NaturalLanguage(text));
                        *last_feedback = "Sent as task text".into();
                        input.clear();
                    }
                }
            }
        }
        KeyCode::Backspace => {
            input.pop();
        }
        KeyCode::Esc => {
            input.clear();
            *last_feedback = "Input cleared — press S to START".into();
        }
        KeyCode::Char(c) => {
            // Digits / letters that are also hotkeys already handled above.
            input.push(c);
        }
        _ => {}
    }
    Ok(false)
}

fn map_hotkey(code: KeyCode, live_auth_pending: bool) -> Option<(UiCommand, &'static str)> {
    if live_auth_pending {
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                return Some((UiCommand::ApproveLive, "LIVE approved"));
            }
            KeyCode::Char('n') | KeyCode::Char('N') => {
                return Some((UiCommand::DenyLive, "LIVE denied"));
            }
            _ => {}
        }
    }
    match code {
        KeyCode::F(1) | KeyCode::Char('s') | KeyCode::Char('S') | KeyCode::Char('1') => {
            Some((UiCommand::Start, "START sent — watch status line"))
        }
        KeyCode::F(2) | KeyCode::Char('x') | KeyCode::Char('X') | KeyCode::Char('2') => {
            Some((UiCommand::Stop, "STOP sent"))
        }
        KeyCode::Char('w') | KeyCode::Char('W') => Some((
            UiCommand::NaturalLanguage("open capital.com workspace".into()),
            "CAPITAL workspace force-open",
        )),
        KeyCode::F(3) | KeyCode::Char('a') | KeyCode::Char('A') | KeyCode::Char('3') => {
            Some((UiCommand::SetMode(WorkMode::Analysis), "Mode ANALYSIS"))
        }
        KeyCode::F(4) | KeyCode::Char('d') | KeyCode::Char('D') | KeyCode::Char('4') => {
            Some((UiCommand::SetMode(WorkMode::Demo), "Mode DEMO"))
        }
        KeyCode::F(5) | KeyCode::Char('l') | KeyCode::Char('L') | KeyCode::Char('5') => {
            Some((UiCommand::SetMode(WorkMode::Live), "Mode LIVE"))
        }
        KeyCode::F(6) | KeyCode::Char('k') | KeyCode::Char('K') | KeyCode::Char('6') => {
            Some((UiCommand::SetStyle(TradeStyle::Scalping), "Style SCALPING"))
        }
        KeyCode::F(7) | KeyCode::Char('t') | KeyCode::Char('T') | KeyCode::Char('7') => {
            Some((UiCommand::SetStyle(TradeStyle::LongerTrade), "Style LONGER"))
        }
        KeyCode::F(8) | KeyCode::Char('g') | KeyCode::Char('G') | KeyCode::Char('8') => {
            Some((UiCommand::Diagnostics, "Diagnostics requested"))
        }
        KeyCode::F(9) | KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Char('9') => {
            Some((UiCommand::AdjustLot(0.01), "Lot +0.01"))
        }
        KeyCode::F(10) | KeyCode::Char('-') | KeyCode::Char('0') => {
            Some((UiCommand::AdjustLot(-0.01), "Lot -0.01"))
        }
        _ => None,
    }
}

fn draw(f: &mut ratatui::Frame, state: &UiViewState, feedback: &str) {
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // title
            Constraint::Length(4), // controls help
            Constraint::Length(5), // market
            Constraint::Length(4), // AI
            Constraint::Min(8),    // modules + errors
            Constraint::Length(3), // gauges
            Constraint::Length(3), // status
            Constraint::Length(3), // input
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
        Line::from("S=START  X=STOP  W=CAPITAL  A=ANALYSIS  D=DEMO  L=LIVE  K=SCALPING  T=LONGER  G=DIAG  +/-=LOT  Esc=clear"),
        Line::from("Or type /workspace then Enter to force-open Capital.com  |  logs\\projectx.log"),
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title("Controls (use letters — F-keys often blocked on MSI/CMD)"),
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
            "Position: {}   W/L: {}/{}   Capture: {}   OCR: {}",
            state.active_position,
            state.win_loss.wins,
            state.win_loss.losses,
            state.capture_ms,
            state.ocr_accuracy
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
        Line::from(truncate(&state.ai_analysis, 120)),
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
                truncate(&m.detail, 28)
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
            .map(|e| Line::from(format!("{}: {}", e.code, truncate(&e.message, 50))))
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

    let status_text = if state.live_auth_pending {
        format!(
            "LIVE AUTH — Y approve / N deny | {}",
            truncate(&state.status_line, 80)
        )
    } else {
        truncate(&state.status_line, 100)
    };
    let status = Paragraph::new(status_text).block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!("Status | last key: {feedback}")),
    );
    f.render_widget(status, root[6]);

    let input_line = Paragraph::new(format!("> {}_", state.input_buffer)).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Command (/start /stop /demo …)"),
    );
    f.render_widget(input_line, root[7]);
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

enum SlashResult {
    Handled(String),
    Quit,
    NotCommand,
}

fn dispatch_slash_command(text: &str, cmd_tx: &Sender<UiCommand>) -> SlashResult {
    let lower = text.trim().to_ascii_lowercase();
    let cmd = lower.strip_prefix('/').unwrap_or(lower.as_str());
    match cmd {
        "start" | "run" => {
            let _ = cmd_tx.send(UiCommand::Start);
            SlashResult::Handled("START via /start".into())
        }
        "stop" | "halt" => {
            let _ = cmd_tx.send(UiCommand::Stop);
            SlashResult::Handled("STOP via /stop".into())
        }
        "analysis" | "analyze" => {
            let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Analysis));
            SlashResult::Handled("ANALYSIS".into())
        }
        "demo" => {
            let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Demo));
            SlashResult::Handled("DEMO".into())
        }
        "live" => {
            let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Live));
            SlashResult::Handled("LIVE".into())
        }
        "scalping" | "scalp" => {
            let _ = cmd_tx.send(UiCommand::SetStyle(TradeStyle::Scalping));
            SlashResult::Handled("SCALPING".into())
        }
        "longer" | "long" => {
            let _ = cmd_tx.send(UiCommand::SetStyle(TradeStyle::LongerTrade));
            SlashResult::Handled("LONGER".into())
        }
        "diag" | "diagnostics" | "test" => {
            let _ = cmd_tx.send(UiCommand::Diagnostics);
            SlashResult::Handled("DIAG".into())
        }
        "lot+" | "lotup" => {
            let _ = cmd_tx.send(UiCommand::AdjustLot(0.01));
            SlashResult::Handled("LOT+".into())
        }
        "lot-" | "lotdown" => {
            let _ = cmd_tx.send(UiCommand::AdjustLot(-0.01));
            SlashResult::Handled("LOT-".into())
        }
        "workspace" | "capital" | "open" => {
            let _ = cmd_tx.send(UiCommand::NaturalLanguage(
                "open capital.com workspace".into(),
            ));
            SlashResult::Handled("OPEN WORKSPACE".into())
        }
        "quit" | "exit" => {
            let _ = cmd_tx.send(UiCommand::Quit);
            SlashResult::Quit
        }
        _ => SlashResult::NotCommand,
    }
}
