use std::{
    io,
    net::UdpSocket,
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, MouseEventKind};
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
    DefaultTerminal, Frame,
};
use BandEqProtocol::GainPackage;

struct Channel {
    name: &'static str,
    /// In 0.5-dB-Schritten: -24 (-12.0 dB) bis +24 (+12.0 dB), 0 = 0.0 dB
    step: i32,
    muted: bool,
}

impl Channel {
    fn from_db(name: &'static str, db: f32, muted: bool) -> Self {
        let step = ((db.clamp(-12.0, 12.0) * 2.0).round() as i32).clamp(-24, 24);
        Self { name, step, muted }
    }

    fn set_from_db(&mut self, db: f32) {
        self.step = ((db.clamp(-12.0, 12.0) * 2.0).round() as i32).clamp(-24, 24);
    }

    fn db_value(&self) -> f32 {
        self.step as f32 * 0.5
    }

    fn percent_value(&self) -> i32 {
        // -24..=24 -> 0..=100%
        (((self.step + 24) as f32 / 48.0) * 100.0).round() as i32
    }

    fn db_label(&self) -> String {
        if self.muted {
            "MUTED".to_string()
        } else {
            let db = self.db_value();
            if db == 0.0 {
                "0.0 dB".to_string()
            } else {
                format!("{db:+.1} dB")
            }
        }
    }
}

struct App {
    channels: Vec<Channel>,
    selected: usize,
    running: bool,
}

impl App {
    fn new() -> Self {
        Self {
            channels: vec![
                Channel::from_db("Low", 0.0, false),
                Channel::from_db("Mid", 0.0, false),
                Channel::from_db("High", 0.0, false),
            ],
            selected: 0,
            running: true,
        }
    }

    fn next_channel(&mut self) {
        self.selected = (self.selected + 1) % self.channels.len();
    }

    fn prev_channel(&mut self) {
        if self.selected == 0 {
            self.selected = self.channels.len() - 1;
        } else {
            self.selected -= 1;
        }
    }

    fn change_steps(&mut self, delta_steps: i32) {
        let ch = &mut self.channels[self.selected];
        ch.step = (ch.step + delta_steps).clamp(-24, 24);
        self.sync_gains();
    }

    fn toggle_mute(&mut self) {
        // Mute aktuell deaktiviert
    }

    fn reset_selected(&mut self) {
        let ch = &mut self.channels[self.selected];
        ch.step = 0; // 0.0 dB
        ch.muted = false;
        self.sync_gains();
    }

    fn apply_polled_gains(&mut self, low: f32, mid: f32, high: f32) {
        if let Some(ch) = self.channels.get_mut(0) {
            ch.set_from_db(low);
        }
        if let Some(ch) = self.channels.get_mut(1) {
            ch.set_from_db(mid);
        }
        if let Some(ch) = self.channels.get_mut(2) {
            ch.set_from_db(high);
        }
    }

    fn sync_gains(&self) {
        let low = self.channels.first().map_or(0.0, Channel::db_value);
        let mid = self.channels.get(1).map_or(0.0, Channel::db_value);
        let high = self.channels.get(2).map_or(0.0, Channel::db_value);
        send_set_package(low, mid, high);
    }
}

fn spawn_gain_poller(interval_ms: u64) -> Receiver<(f32, f32, f32)> {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let socket = match UdpSocket::bind("127.0.0.1:0") {
            Ok(s) => s,
            Err(_) => return,
        };
        let _ = socket.set_read_timeout(Some(Duration::from_millis(100)));

        loop {
            let pkt = GainPackage::Get {
                magic_byte: 9,
                r_id: 8,
            };
            let bytes = pkt.pack();
            let _ = socket.send_to(&bytes, "127.0.0.1:9001");

            let mut buf = [0u8; 64];
            if let Ok((len, _)) = socket.recv_from(&mut buf) {
                if let Some(GainPackage::GetReturn {
                                gain_high,
                                gain_low,
                                gain_mid,
                                ..
                            }) = GainPackage::unpack(&buf[..len])
                {
                    let _ = tx.send((gain_low, gain_mid, gain_high));
                }
            }

            thread::sleep(Duration::from_millis(interval_ms));
        }
    });

    rx
}

pub fn send_set_package(low: f32, mid: f32, high: f32) {
    if let Ok(socket) = UdpSocket::bind("127.0.0.1:0") {
        let pkt = GainPackage::Set {
            magic_byte: 9,
            gain_low: low,
            gain_mid: mid,
            gain_high: high,
        };
        let bytes = pkt.pack();
        let _ = socket.send_to(&bytes, "127.0.0.1:9001");
    }
}

fn main() -> io::Result<()> {
    let mut terminal = ratatui::init();
    crossterm::execute!(io::stdout(), crossterm::event::EnableMouseCapture)?;

    let gain_poller = spawn_gain_poller(500);
    let res = run_app(&mut terminal, gain_poller);

    crossterm::execute!(io::stdout(), crossterm::event::DisableMouseCapture)?;
    ratatui::restore();
    res
}

fn run_app(terminal: &mut DefaultTerminal, puller: Receiver<(f32, f32, f32)>) -> io::Result<()> {
    let mut app = App::new();
    let tick_rate = Duration::from_millis(33);
    let mut last_tick = Instant::now();

    while app.running {
        terminal.draw(|frame| draw_ui(frame, &app))?;

        let timeout = tick_rate.saturating_sub(last_tick.elapsed());
        if event::poll(timeout)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => app.running = false,
                    KeyCode::Right | KeyCode::Tab | KeyCode::Char('l') => app.next_channel(),
                    KeyCode::Left | KeyCode::BackTab | KeyCode::Char('h') => app.prev_channel(),
                    // 1 Step = 0.5 dB
                    KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('+') => app.change_steps(1),
                    KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('-') => app.change_steps(-1),
                    // 5 Steps = 2.5 dB
                    KeyCode::PageUp => app.change_steps(5),
                    KeyCode::PageDown => app.change_steps(-5),
                    KeyCode::Char('m') | KeyCode::Char(' ') => app.toggle_mute(),
                    KeyCode::Char('r') | KeyCode::Char('0') => app.reset_selected(),
                    _ => {}
                },
                Event::Mouse(mouse) => match mouse.kind {
                    MouseEventKind::ScrollUp => app.change_steps(1),
                    MouseEventKind::ScrollDown => app.change_steps(-1),
                    _ => {}
                },
                _ => {}
            }
        }

        if last_tick.elapsed() >= tick_rate {
            while let Ok((low, mid, high)) = puller.try_recv() {
                app.apply_polled_gains(low, mid, high);
            }
            last_tick = Instant::now();
        }
    }

    Ok(())
}

fn draw_ui(frame: &mut Frame, app: &App) {
    let root = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(10),
        Constraint::Length(3),
    ])
        .split(frame.area());

    let active_ch = &app.channels[app.selected];
    let header_text = Line::from(vec![
        Span::styled(" TUI Mixer ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::raw("│ Fokus: "),
        Span::styled(
            format!(
                "{} ({}, {}%)",
                active_ch.name,
                active_ch.db_label(),
                active_ch.percent_value()
            ),
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        ),
    ]);
    let header = Paragraph::new(header_text)
        .block(Block::default().borders(Borders::ALL).title(" Audio Control "));
    frame.render_widget(header, root[0]);

    let channel_constraints: Vec<Constraint> = app
        .channels
        .iter()
        .map(|_| Constraint::Ratio(1, app.channels.len() as u32))
        .collect();
    let columns = Layout::horizontal(channel_constraints).split(root[1]);

    for (idx, channel) in app.channels.iter().enumerate() {
        draw_channel(frame, columns[idx], channel, idx == app.selected);
    }

    let help = Line::from(vec![
        key_hint("←/→ / Tab", "Kanal"),
        key_hint("↑/↓", "±0.5 dB"),
        key_hint("PgUp/Dn", "±2.5 dB"),
        key_hint("R", "0.0 dB"),
        key_hint("Q / Esc", "Beenden"),
    ]);
    let footer = Paragraph::new(help)
        .alignment(Alignment::Center)
        .block(Block::default().borders(Borders::ALL).title(" Steuerung "));
    frame.render_widget(footer, root[2]);
}

fn draw_channel(frame: &mut Frame, area: Rect, ch: &Channel, is_selected: bool) {
    let border_style = if is_selected {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let title = if is_selected {
        format!(" ▸ {} ◂ ", ch.name)
    } else {
        format!(" {} ", ch.name)
    };

    let outer = Block::default()
        .borders(Borders::ALL)
        .border_style(border_style)
        .title(title)
        .title_alignment(Alignment::Center);

    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(4),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
        .split(inner);

    let pct = Paragraph::new(format!("{:>3}%", ch.percent_value()))
        .alignment(Alignment::Center)
        .style(Style::default().add_modifier(Modifier::BOLD));
    frame.render_widget(pct, parts[0]);

    render_vertical_slider(frame, parts[1], ch.db_value(), ch.muted, is_selected);

    let (mute_label, mute_style) = if ch.muted {
        ("[MM]", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD))
    } else {
        ("[OO]", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD))
    };
    frame.render_widget(
        Paragraph::new(mute_label).alignment(Alignment::Center).style(mute_style),
        parts[2],
    );

    frame.render_widget(
        Paragraph::new(ch.db_label())
            .alignment(Alignment::Center)
            .style(Style::default().fg(Color::Gray)),
        parts[3],
    );
}

fn render_vertical_slider(frame: &mut Frame, area: Rect, db: f32, muted: bool, selected: bool) {
    if area.height == 0 || area.width < 4 {
        return;
    }

    let total_rows = area.height as usize;
    let mid_row = total_rows / 2;
    let half_span = mid_row.max(1) as f32;
    let offset_rows = ((db.abs() / 12.0) * half_span).round() as usize;

    let mut lines = Vec::with_capacity(total_rows);
    for row in 0..total_rows {
        let is_active = if db > 0.0 {
            row <= mid_row && (mid_row - row) < offset_rows
        } else if db < 0.0 {
            row >= mid_row && (row - mid_row) < offset_rows
        } else {
            false
        };

        let row_db = ((mid_row as f32 - row as f32) / half_span) * 12.0;

        let (glyph, color) = if is_active {
            if muted {
                ("▓▓", Color::DarkGray)
            } else if db > 0.0 && row_db >= 6.0 {
                ("██", Color::Red)
            } else if db > 0.0 {
                ("██", Color::Green)
            } else if db < 0.0 && row_db <= -6.0 {
                ("██", Color::Rgb(0, 210, 235))
            } else if db < 0.0 {
                ("██", Color::Cyan)
            } else {
                ("──", Color::LightBlue)
            }
        } else if row == mid_row {
            ("──", Color::LightBlue)
        } else {
            ("░░", Color::DarkGray)
        };

        let left_rail = if selected { "│" } else { " " };
        let right_rail = if selected { "│" } else { " " };

        lines.push(Line::from(vec![
            Span::styled(left_rail, Style::default().fg(Color::DarkGray)),
            Span::styled(glyph, Style::default().fg(color)),
            Span::styled(right_rail, Style::default().fg(Color::DarkGray)),
        ]));
    }

    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), area);
}

fn key_hint<'a>(key: &'a str, desc: &'a str) -> Span<'a> {
    Span::styled(
        format!(" [{key}] {desc} "),
        Style::default().fg(Color::White),
    )
}