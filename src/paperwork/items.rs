//! What each paper asks for. Invoices and similar have their own screen.
use super::Action::{self, *};
use crate::form::{Item, Look::*, Value, When::*, filled, line, one, rows, text};

const TRADE: &str = "Prodej|Selling";
const BUY: &str = "Nákup a výdaje|Buying and expenses";
const WORK: &str = "Práce|Work";
const PRINT: &str = "K tisku|To print";
const CHECK: &str = "Kontrola čísel|Number checks";

const fn paper(action: Action, group: &'static str, name: &'static str, tags: &'static str) -> Item<Action> {
    Item::new(action, "invoices", group, name, &[], Picture).when(Own).tags(tags)
}
/// Filled sections with their headings, empty ones are left out.
fn cv(v: &[Value]) -> String {
    let mut out = vec![one(&v[0]).to_owned()];
    out.extend(one(&v[1]).lines().chain(one(&v[2]).lines()).map(str::to_owned));
    let table = |v: &Value| filled(v).iter().map(|r| r.split(';').filter(|c| !c.is_empty()).collect::<Vec<_>>().join("   ")).collect::<Vec<_>>().join("\n");
    for (name, body) in [("Praxe", table(&v[3])), ("Vzdělání", table(&v[4])), ("Dovednosti", one(&v[5]).to_owned())] {
        if !body.trim().is_empty() {
            out.push(format!("# {name}"));
            out.push(body);
        }
    }
    out.join("\n")
}
fn letter(v: &[Value]) -> String {
    let [name, contact, to, subject, body] = [0, 1, 2, 3, 4].map(|i| one(&v[i]).trim());
    [name, contact, "", to, "", &format!("# {subject}"), body, "", name].join("\n")
}

pub const ITEMS: &[Item<Action>] = &[
    paper(Invoice, TRADE, "Faktura|Invoice", "faktura daňový doklad dph qr platba účet vat bill"),
    paper(Proforma, TRADE, "Zálohová faktura|Pro forma invoice", "záloha proforma předem advance"),
    paper(Timesheet, TRADE, "Faktura za hodiny práce|Invoice for hours", "hodinová sazba práce výkaz"),
    paper(Credit, TRADE, "Dobropis|Credit note", "opravný daňový doklad vrácení refund"),
    paper(Quote, TRADE, "Cenová nabídka|Quote", "nabídka rozpočet estimate"),
    paper(Delivery, TRADE, "Dodací list|Delivery note", "dodání zboží"),
    paper(Receipt, TRADE, "Účtenka|Receipt", "paragon stvrzenka příjmový"),
    paper(Order, BUY, "Objednávka|Purchase order", "objednat nákup"),
    paper(Expense, BUY, "Vyúčtování výdajů|Expense report", "cesťák cestovní náhrady výdaje travel"),
    Item::new(Cv, "paperwork", WORK, "Životopis|CV", &[
        line("Jméno|Name", "Eva Nová"), text("Kontakt|Contact", 3, "Brno\neva@example.cz"), text("O mně|About me", 3, "").maybe(),
        rows("Praxe|Experience", &["Roky|Years", "Pozice|Position", "Firma|Company"], "2020–2026;Technik;Dílny Brno"),
        rows("Vzdělání|Education", &["Roky|Years", "Obor|Field", "Škola|School"], "2016–2020;Elektrotechnika;SPŠ Brno"),
        text("Dovednosti|Skills", 3, "Řidičský průkaz B").maybe(),
    ], Text).with(cv).saves("Uložit PDF|Save PDF").tags("cv resume práce zaměstnání"),
    Item::new(Letter, "paperwork", WORK, "Motivační dopis|Cover letter", &[
        line("Jméno|Name", "Eva Nová"), text("Kontakt|Contact", 2, "Brno, eva@example.cz"), text("Komu|To", 2, "Dílny s.r.o."), line("Věc|Subject", "Pozice technika"),
        text("Dopis|Letter", 8, "Vážená paní,\nmám zájem o pozici technika."),
    ], Text).with(letter).saves("Uložit PDF|Save PDF").tags("dopis žádost práce application"),
    Item::new(Card, "paperwork", PRINT, "Vizitka|Business card", &[
        line("Jméno|Name", "Jan Novák"), line("Pozice|Position", "Technik").maybe(), line("Firma|Company", "").maybe(), line("Telefon|Phone", "").maybe(), line("E-mail|Email", "jan@example.org").maybe(), line("Web", "").maybe(),
    ], Text).with(|v| v.iter().map(one).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n")).saves("Uložit PDF|Save PDF").tags("navštívenka vizitky"),
    Item::new(Labels, "paperwork", PRINT, "Arch štítků|Sheet of labels", &[text("Štítky, mezi nimi prázdný řádek|Labels with an empty line between them", 8, "Jan Novák\nDlouhá 1\n602 00 Brno\n\nKrabice 2")], Text).saves("Uložit PDF|Save PDF").tags("samolepky adresy labels stickers").note("Na A4 je 24 štítků, tři vedle sebe. Text se sám zmenší, aby se vešel.|A4 holds 24 labels, three in a row. The text shrinks to fit."),
    Item::new(Ico, "paperwork", CHECK, "Zkontrolovat IČO|Check a Czech company ID", &[line("IČO|Company ID", "27074358")], Answer("", "")).tags("ičo ico firma"),
    Item::new(Dic, "paperwork", CHECK, "Zkontrolovat DIČ|Check VAT numbers", &[text("DIČ, každé na řádek|VAT numbers, one per line", 5, "CZ27074358\nDE136695976")], Table).tags("dič dic dph vat eu evropa slovensko německo").note("Celá Evropská unie a Británie. Kontroluje tvar a kontrolní číslici, ne registr plátců.|The whole European Union and Britain. Checks the shape and the check digit, not the register."),
    Item::new(Iban, "paperwork", CHECK, "Zkontrolovat IBAN|Check an IBAN", &[line("IBAN", "GB82 WEST 1234 5698 7654 32")], Answer("IBAN je v pořádku|The IBAN is valid", "")).tags("iban účet banka account"),
    Item::new(Account, "paperwork", CHECK, "Číslo účtu na IBAN|Czech account to IBAN", &[line("Číslo účtu|Account number", "19-2000145399/0800")], Answer("IBAN", "")).tags("iban účet banka převod"),
];
