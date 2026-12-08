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
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match key.code {
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        let _ = cmd_tx.send(UiCommand::Quit);
                        break;
                    }
                    KeyCode::F(1) | KeyCode::Char('1') if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::Start);
                    }
                    KeyCode::F(2) | KeyCode::Char('2') if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::Stop);
                    }
                    KeyCode::F(3) if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Analysis));
                    }
                    KeyCode::F(4) if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Demo));
                    }
                    KeyCode::F(5) if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::SetMode(WorkMode::Live));
                    }
                    KeyCode::F(6) if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::SetStyle(TradeStyle::Scalping));
                    }
                    KeyCode::F(7) if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::SetStyle(TradeStyle::LongerTrade));
                    }
                    KeyCode::F(8) if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::Diagnostics);
                    }
                    KeyCode::F(9) if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::AdjustLot(0.01));
                    }
                    KeyCode::F(10) if input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::AdjustLot(-0.01));
                    }
                    KeyCode::Char('y') if state.live_auth_pending && input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::ApproveLive);
                    }
                    KeyCode::Char('n') if state.live_auth_pending && input.is_empty() => {
                        let _ = cmd_tx.send(UiCommand::DenyLive);
                    }
                    KeyCode::Enter => {
                        let text = input.trim().to_string();
                        if !text.is_empty() {
                            let _ = cmd_tx.send(UiCommand::NaturalLanguage(text));
                            input.clear();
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
            Constraint::Length(3),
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

    let controls = Paragraph::new(
        "F1/1 START  F2/2 STOP  F3 ANALYSIS  F4 DEMO  F5 LIVE  F6 SCALPING  F7 LONGER TRADE  F8 DIAGNOSTICS  F9/F10 LOT±  Ctrl+C quit",
    )
    .block(Block::default().borders(Borders::ALL).title("Controls"));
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
