//! What each time and planning tool asks for.
use super::Action::{self, *};
use crate::form::{Item, Look::*, Value, When::*, date, line, list, num, one, pick, rows, text, time, zone};

const ZONES: &str = "Časová pásma|Time zones";
const PLAN: &str = "Kalendář|Calendar";
const FOCUS: &str = "Odpočet a soustředění|Countdown and focus";
const BOARDS: &str = "Plány|Plans";
const MONEY: &str = "Peníze|Money";
const KC: &str = "Kč|";

/// Several lines of one cell travel as one line.
fn cells(v: &[Value]) -> String {
    v.iter().map(|x| one(x).trim().replace(['\r'], "").replace('\n', "\\n")).collect::<Vec<_>>().join("\n")
}
fn moment(day: &Value, time: &Value) -> String {
    let day = crate::form::day(one(day)).map_or_else(|| one(day).to_owned(), |d| d.to_string());
    format!("{day} {:0>5}", one(time).trim())
}

pub const ITEMS: &[Item<Action>] = &[
    Item::new(World, "zones", ZONES, "Kolik je hodin ve světě|World clock", &[zone("První místo|First place", "Europe/Prague"), zone("Druhé místo|Second place", "Asia/Tokyo"), zone("Třetí místo|Third place", "America/New_York")], Table)
        .with(|v| format!("now;{}", v.iter().map(one).collect::<Vec<_>>().join(";"))).when(Second).tags("světový čas čas pásmo hodiny world"),
    Item::new(Convert, "zones", ZONES, "Převést čas do jiného pásma|Convert time to another zone", &[
        date("Den|Day", 0, "2026-07-01"), time("Čas|Time", "12:00"), zone("Z místa|From", "Europe/Prague"), zone("Do místa|To", "America/New_York"),
    ], Answer("", "")).with(|v| format!("{};{};{}", moment(&v[0], &v[1]), one(&v[2]), one(&v[3]))).tags("časové pásmo timezone"),
    Item::new(Meeting, "zones", ZONES, "Najít společný čas schůzky|Find a meeting time", &[
        date("Den|Day", 1, "2026-07-01"), zone("První místo|First place", "Europe/Prague"), zone("Druhé místo|Second place", "America/New_York"),
    ], Table).tags("schůzka porada pásma overlap").note("Hledá půlhodiny, kdy je ve všech místech mezi 9. a 17. hodinou všedního dne.|Looks for half-hours when it is between 9 and 17 on a working day in all places."),
    Item::new(Calendar, "zones", PLAN, "Kalendář měsíce do PDF|Month calendar as PDF", &[
        num("Rok|Year", "", "2026"), pick("Měsíc|Month", &[
            ("01", "leden|January"), ("02", "únor|February"), ("03", "březen|March"), ("04", "duben|April"), ("05", "květen|May"), ("06", "červen|June"),
            ("07", "červenec|July"), ("08", "srpen|August"), ("09", "září|September"), ("10", "říjen|October"), ("11", "listopad|November"), ("12", "prosinec|December"),
        ], "12"),
    ], Table).saves("Uložit PDF|Save PDF").with(|v| format!("{}-{}", one(&v[0]).trim(), one(&v[1]))).tags("kalendář svátky tisk print"),
    Item::new(Ics, "zones", PLAN, "Událost do kalendáře ICS|Calendar event ICS", &[
        line("Název|Title", "Porada"), date("Den|Day", 1, "2026-07-01"), time("Začátek|Start", "10:00"), zone("Místo|Place", "Europe/Prague"), num("Délka|Length", "minut|minutes", "45"),
    ], Text).saves("Uložit událost|Save the event").with(|v| format!("{};{};{};{}", one(&v[0]), moment(&v[1], &v[2]), one(&v[3]), one(&v[4]).trim())).tags("ics google outlook pozvánka event"),
    Item::new(Countdown, "zones", FOCUS, "Odpočet do data|Countdown to a date", &[date("Den|Day", 7, "2030-01-01"), time("Čas|Time", "12:00")], Answer("Zbývá|Left", ""))
        .with(|v| {
            let target = moment(&v[0], &v[1]);
            // The engine counts in UTC, people think in their own time.
            let local = chrono::NaiveDateTime::parse_from_str(&target, "%Y-%m-%d %H:%M").ok().and_then(|t| t.and_local_timezone(chrono::Local).earliest());
            format!("{};now", local.map_or(target, |t| t.to_utc().format("%Y-%m-%d %H:%M").to_string()))
        }).when(Second).tags("odpočítávání vánoce countdown"),
    Item::new(Pomodoro, "zones", FOCUS, "Pomodoro", &[num("Práce|Work", "minut|minutes", "25"), num("Krátká pauza|Short break", "minut|minutes", "5"), num("Dlouhá pauza|Long break", "minut|minutes", "15")], Picture).when(Own).tags("soustředění časovač focus timer"),
    Item::new(Gantt, "planning", BOARDS, "Harmonogram, Ganttův graf|Schedule, Gantt chart", &[rows("Úkoly|Tasks", &["Úkol|Task", "@Začátek|Start", "@Konec|End"], "Návrh;2026-03-01;2026-03-05\nVýroba;2026-03-06;2026-03-14")], Picture).lines().tags("gantt projekt úkoly project"),
    Item::new(Swot, "planning", BOARDS, "SWOT", &[
        text("Silné stránky|Strengths", 3, "Kvalita"), text("Slabé stránky|Weaknesses", 3, "Kapacita"), text("Příležitosti|Opportunities", 3, "Export"), text("Hrozby|Threats", 3, "Konkurence"),
    ], Picture).with(cells).tags("swot analýza firma analysis"),
    Item::new(Canvas, "planning", BOARDS, "Model podnikání, Canvas|Business Model Canvas", &[
        text("Partneři|Partners", 2, "Partneři"), text("Činnosti|Activities", 2, "Činnosti"), text("Zdroje|Resources", 2, "Zdroje"), text("Přínos zákazníkovi|Value proposition", 2, "Hodnota"),
        text("Vztahy|Relationships", 2, "Vztahy"), text("Kanály|Channels", 2, "Kanály"), text("Zákazníci|Customers", 2, "Zákazníci"), text("Náklady|Costs", 2, "Náklady"), text("Příjmy|Revenue", 2, "Příjmy"),
    ], Picture).with(cells).tags("canvas firma podnikání startup"),
    Item::new(Flow, "planning", MONEY, "Peněžní tok|Cash flow", &[num("Na začátku|Opening balance", KC, "1000"), rows("Měsíce|Months", &["#Příjem|Income", "#Výdaj|Expense"], "500;300\n200;500")], Table).lines().tags("cash flow příjmy výdaje rozpočet budget"),
    Item::new(Worth, "planning", MONEY, "Čisté jmění|Net worth", &[rows("Majetek a dluhy|Assets and debts", &["#Majetek|Asset", "#Dluh|Debt"], "10000;3500")], Answer("Čisté jmění|Net worth", KC)).lines().tags("majetek dluhy assets"),
    Item::new(Cost, "planning", MONEY, "Kolik stojí schůzka|Cost of a meeting", &[num("Délka|Length", "minut|minutes", "30"), list("Hodinové sazby účastníků|Hourly rates of people", KC, "400;600")], Answer("Schůzka stojí|The meeting costs", KC)).tags("porada náklady meeting"),
];
