use clap::{Arg, Command};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Clear, Gauge, Paragraph, Wrap},
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
enum Answer {
    Yes,
    Neither,
    No,
    NA,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Item {
    id: usize,
    principle: String,
    text: String,
    answer: Option<Answer>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SaveState {
    items: Vec<Item>,
    last_updated: String,
    version: u32,
}

struct App {
    items: Vec<Item>,
    current_idx: usize, // index into items of the next unanswered item
    save_path: PathBuf,
    last_save: Instant,
}

impl App {
    fn new(save_path: PathBuf) -> io::Result<Self> {
        let items = if save_path.exists() {
            let s = fs::read_to_string(&save_path)?;
            let st: SaveState = serde_json::from_str(&s).unwrap_or_else(|_| SaveState {
                items: seed_items(),
                last_updated: String::new(),
                version: 1,
            });
            merge_seed_with_saved(st.items)
        } else {
            seed_items()
        };
        let current_idx = first_unanswered(&items).unwrap_or(0);
        Ok(Self {
            items,
            current_idx,
            save_path,
            last_save: Instant::now(),
        })
    }

    fn mark(&mut self, ans: Answer) {
        if let Some(idx) = next_unanswered_from(&self.items, self.current_idx) {
            self.items[idx].answer = Some(ans);
            self.current_idx = next_unanswered_from(&self.items, idx + 1)
                .unwrap_or_else(|| first_unanswered(&self.items).unwrap_or(0));
        }
        let _ = self.save();
    }

    fn skip(&mut self) {
        if let Some(idx) = next_unanswered_from(&self.items, self.current_idx) {
            self.current_idx = next_unanswered_from(&self.items, idx + 1)
                .unwrap_or_else(|| first_unanswered(&self.items).unwrap_or(0));
        }
    }

    fn is_done(&self) -> bool {
        self.items.iter().all(|i| i.answer.is_some())
    }

    fn progress(&self) -> (usize, usize) {
        let total = self.items.len();
        let done = self.items.iter().filter(|i| i.answer.is_some()).count();
        (done, total)
    }

    fn current_item(&self) -> Option<&Item> {
        next_unanswered_from(&self.items, self.current_idx).map(|idx| &self.items[idx])
    }

    fn save(&mut self) -> io::Result<()> {
        if self.last_save.elapsed() < Duration::from_millis(50) {
            return Ok(());
        }
        let st = SaveState {
            items: self.items.clone(),
            last_updated: chrono::Utc::now().to_rfc3339(),
            version: 1,
        };
        let json = serde_json::to_string_pretty(&st).unwrap();
        fs::write(&self.save_path, json)?;
        self.last_save = Instant::now();
        Ok(())
    }
}

fn first_unanswered(items: &[Item]) -> Option<usize> {
    items.iter().position(|i| i.answer.is_none())
}
fn next_unanswered_from(items: &[Item], start: usize) -> Option<usize> {
    items
        .iter()
        .enumerate()
        .skip(start)
        .find(|(_, i)| i.answer.is_none())
        .map(|(i, _)| i)
}

fn merge_seed_with_saved(saved: Vec<Item>) -> Vec<Item> {
    let seed = seed_items();
    let mut out: Vec<Item> = Vec::with_capacity(seed.len());
    for s in seed {
        if let Some(existing) = saved
            .iter()
            .find(|e| e.principle == s.principle && e.text == s.text)
        {
            out.push(Item {
                answer: existing.answer,
                ..s
            });
        } else {
            out.push(s);
        }
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let matches = Command::new("Heuristic Checklist TUI")
        .about("Fill the usability checklist in your terminal. Answers are saved to JSON.")
        .arg(
            Arg::new("file")
                .long("file")
                .short('f')
                .num_args(1)
                .help("Path to save/load JSON state (default: ./checklist_state.json)"),
        )
        .get_matches();

    let save_path = matches
        .get_one::<String>("file")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("checklist_state.json"));

    let mut app = App::new(save_path)?;

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = run_app(&mut terminal, &mut app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    if let Err(e) = res {
        eprintln!("Error: {e}");
    }
    Ok(())
}

fn run_app<B: ratatui::backend::Backend>(
    terminal: &mut Terminal<B>,
    app: &mut App,
) -> io::Result<()> {
    loop {
        terminal.draw(|f| ui(f, app))?;

        if crossterm::event::poll(Duration::from_millis(200))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            match key.code {
                KeyCode::Char('1') => app.mark(Answer::Yes),
                KeyCode::Char('2') => app.mark(Answer::Neither),
                KeyCode::Char('3') => app.mark(Answer::No),
                KeyCode::Char('4') => app.mark(Answer::NA),
                KeyCode::Char('k') | KeyCode::Tab | KeyCode::Right | KeyCode::Down => app.skip(),
                KeyCode::Char('q') | KeyCode::Esc => break,
                _ => {}
            }
        }
        if app.is_done()
            && crossterm::event::poll(Duration::from_millis(1200))?
            && let Event::Key(_) = event::read()?
        {
            break;
        }
    }
    Ok(())
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let v = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(v[1])[1]
}

fn ui(f: &mut Frame, app: &App) {
    let size = f.size();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(3),
        ])
        .split(size);

    // Header
    let (done, total) = app.progress();
    let gauge = Gauge::default()
        .ratio(done as f64 / total as f64)
        .label(format!(" Progress: {done}/{total} "))
        .use_unicode(true)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Heuristic Evaluation"),
        );
    f.render_widget(gauge, chunks[0]);

    if app.is_done() {
        let rect = centered_rect(70, 40, size);
        let text = Text::from(vec![
            Line::from(Span::styled(
                "All items completed 🎉",
                Style::default().add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from("Press any key to exit."),
            Line::from(""),
            Line::from("You can re-run to review or tweak the JSON file directly."),
        ]);
        let p = Paragraph::new(text)
            .block(Block::default().borders(Borders::ALL).title("Done"))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true });
        f.render_widget(Clear, rect);
        f.render_widget(p, rect);
        return;
    }

    // Current question
    let item = app.current_item().unwrap_or(&app.items[0]);
    let body: Vec<Line> = vec![
        Line::from(Span::styled(
            format!("Principle: {}", item.principle),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(item.text.clone()),
        Line::from(""),
        Line::from(Span::styled(
            "Choose an option:",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from("  [1] Yes     (1 point)"),
        Line::from("  [2] Neither (0.5 point)"),
        Line::from("  [3] No      (0 points)"),
        Line::from("  [4] N/A     (excluded from total)"),
        Line::from(""),
        Line::from(Span::styled(
            "[k] Skip   [q] Quit",
            Style::default().add_modifier(Modifier::ITALIC),
        )),
    ];

    let para = Paragraph::new(Text::from(body))
        .wrap(Wrap { trim: true })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!("Item {}", item.id)),
        );
    f.render_widget(para, chunks[1]);

    // Footer
    let footer = Paragraph::new(Text::from(vec![Line::from(
        "Saved to JSON after each action.",
    )]))
    .block(Block::default().borders(Borders::ALL).title("Hints"))
    .alignment(Alignment::Center);
    f.render_widget(footer, chunks[2]);
}

// --- Checklist seed data (15 principles, 60 questions) ---
fn seed_items() -> Vec<Item> {
    let mut v = Vec::new();

    macro_rules! add {
        ($principle:expr, [$($q:expr),* $(,)?]) => {{
            let p = $principle.to_string();
            for (i, q) in [$($q),*].into_iter().enumerate() {
                v.push(Item {
                    id: v.len() + i + 1,
                    principle: p.clone(),
                    text: q.to_string(),
                    answer: None,
                });
            }
        }}
    }

    add!(
        "1. Visibility and system state",
        [
            "Does the application include a visible title page, section or site?",
            "Does the user always know where it is located?",
            "Does the user always know what the system or application is doing?",
            "Are the links clearly defined?",
            "Can all actions be visualized directly? (No other actions are required)",
        ]
    );

    add!(
        "2. Connection to the real world, metaphors & human objects",
        [
            "Does information appear in a logical order for the user?",
            "Does the design of the icons correspond to everyday objects?",
            "Does every icon do the action that you expect?",
            "Does the system use phrases and concepts familiar to the user?",
        ]
    );

    add!(
        "3. User control and freedom",
        [
            "Is there a link to come back to initial state or homepage?",
            "Are the functions “undo” and “re-do” implemented?",
            "Is it easy to come back to an earlier state of the application?",
        ]
    );

    add!(
        "4. Consistency and standards",
        [
            "Do link labels have the same names as their destinations?",
            "Do the same actions always have the same results?",
            "Do the icons have the same meaning everywhere?",
            "Is the information displayed consistently on every page?",
            "Are the colours of the links standard? If not, are they suitable for its use?",
            "Do navigation elements follow the standards? (Buttons, check box, ...)",
        ]
    );

    add!(
        "5. Recognition rather than memory, learning & anticipation",
        [
            "Is it easy to use the system for the first time?",
            "Is it easy to locate information that has already been searched for before?",
            "Can you use the system at all times without remembering previous screens?",
            "Is all content needed for navigation or task found in the “current screen”?",
            "Is the information organized according to logic familiar to the end user?",
        ]
    );

    add!(
        "6. Flexibility and efficiency of use",
        [
            "Are there keyboard shortcuts for common actions?",
            "If there are, is it clear how to use them?",
            "Is it possible to easily perform an action done earlier?",
            "Does the design adapt to the changes of screen resolution?",
            "Is the use of accelerators visible to the normal user?",
            "Does it always keep the user busy? (without unnecessary delays)",
        ]
    );

    add!(
        "7. Help users recognize, diagnose and recover from errors",
        [
            "Does it display a message before taking irreversible actions?",
            "Are errors shown in real time?",
            "Is the error message that appears easily interpretable?",
            "Is some code also used to reference the error?",
        ]
    );

    add!(
        "8. Error prevention",
        [
            "Does a confirmation message appear before taking the action?",
            "Is it clear what information needs to be entered in each box on a form?",
            "Does the search engine tolerate typos and spelling errors?",
        ]
    );

    add!(
        "9. Aesthetic and minimalist design",
        [
            "Is used a design without redundancy of information?",
            "Is the information short, concise and accurate?",
            "Is each item of information different from the rest and not confused?",
            "Is the text well organized, with short sentences and quick to interpret?",
        ]
    );

    add!(
        "10. Help and documentation",
        [
            "Is there the \"help\" option?",
            "If so, is it visible and easy to access?",
            "Is the help section aimed at solving problems?",
            "Is there a section of frequently asked questions (FAQ)?",
            "Is the help documentation clear, with examples?",
        ]
    );

    add!(
        "11. Save the state and protect the work",
        [
            "Can users continue from a previous state (where they had previously been or from another device)?",
            "Is \"Autosave\" implemented?",
            "Does the system have a good response to external failures? (Power cut, internet not working, ...)",
        ]
    );

    add!(
        "12. Colour and readability",
        [
            "Do the fonts have an adequate size?",
            "Do the fonts use colours with sufficient contrast with the background?",
            "Do background images or patterns allow the content to be read?",
            "Does it consider people with reduced vision?",
        ]
    );

    add!(
        "13. Autonomy",
        [
            "Does it keep the user informed of system status?",
            "Moreover, is the system status visible and updated?",
            "Can the user take their own decisions? (Personalization)",
        ]
    );

    add!(
        "14. Defaults",
        [
            "Does the system or device give the option to return to factory settings?",
            "If so, does it clearly indicate the consequences of the action?",
            "Is the term \"Default\" used?",
        ]
    );

    add!(
        "15. Latency reduction",
        [
            "Is the execution of heavy work transparent to the user?",
            "While running heavy tasks, is remaining time or some animation shown?",
        ]
    );

    v
}
