//! What each office tool asks for.
use super::Action::{self, *};
use crate::form::{Item, Look::*, When::*, file, line, num, one, packed, pick, text};

const SHEETS: &str = "Excel";
const DOCS: &str = "Dokumenty|Documents";
const MAKE: &str = "Vytvořit|Create";
const MAIL: &str = "E-maily|Emails";
const BOOK: &[&str] = &["xlsx", "xlsm", "xls", "xlsb", "ods"];
const TEXTS: &[&str] = &["docx", "odt", "pptx", "epub"];
const PAGES: &[&str] = &["docx", "odt", "epub"];
const LETTERS: &[&str] = &["eml", "msg"];

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Sheets, "office", SHEETS, "Listy v sešitu|Sheets in a workbook", &[file("Sešit|Workbook", BOOK, "/example.xlsx")], Text).when(Button("Přečíst|Read")).tags("xlsx excel listy"),
    Item::new(XlsxCsv, "office", SHEETS, "Excel na CSV|Excel to CSV", &[file("Sešit|Workbook", BOOK, "/example.xlsx"), line("List, prázdné je první|Sheet, empty is the first", "Data").maybe()], Table).lines().when(Button("Převést|Convert")).tags("xlsx xls ods csv libreoffice calc"),
    Item::new(XlsxJson, "office", SHEETS, "Excel na JSON|Excel to JSON", &[file("Sešit|Workbook", BOOK, "/example.xlsx"), line("List, prázdné je první|Sheet, empty is the first", "").maybe()], Text).lines().when(Button("Převést|Convert")).tags("xlsx json"),
    Item::new(CreateXlsx, "office", SHEETS, "Tabulka CSV do Excelu|CSV table to Excel", &[text("Tabulka CSV, první řádek je hlavička|CSV table, the first row is a header", 7, "Jméno;Datum;Cena\nEva;2026-03-01;42,50")], Table).saves("Uložit sešit Excel|Save the Excel workbook").tags("xlsx vytvořit sešit"),
    Item::new(DocText, "office", DOCS, "Text z dokumentu|Text from a document", &[file("Dokument|Document", TEXTS, "/example.docx")], Text).when(Button("Přečíst|Read")).tags("docx word odt pptx powerpoint epub kniha"),
    Item::new(DocMd, "office", DOCS, "Dokument na Markdown|Document to Markdown", &[file("Dokument|Document", TEXTS, "/example.docx")], Text).when(Button("Převést|Convert")).tags("docx word odt pptx epub md"),
    Item::new(DocPdf, "office", DOCS, "Dokument do PDF|Document to PDF", &[file("Dokument|Document", PAGES, "/example.docx")], Text).when(Button("Přečíst|Read")).saves("Uložit PDF|Save PDF").tags("docx word odt epub kniha převést pdf").note("Zachová nadpisy, seznamy, tabulky, odkazy, zvýraznění a obrázky, přidá záložky a čísla stránek. Přesný vzhled umí nástroj Dokumenty a PDF s LibreOffice.|Keeps headings, lists, tables, links, emphasis and pictures, adds bookmarks and page numbers. For the exact look use Documents & PDF with LibreOffice."),
    Item::new(SlidesPdf, "office", DOCS, "PowerPoint do PDF|PowerPoint to PDF", &[
        file("Prezentace|Presentation", &["pptx"], "/example.pptx"), line("Snímky, prázdné jsou všechny|Slides, empty are all", "").maybe(),
        pick("Skryté snímky|Hidden slides", &[("no", "vynechat|leave out"), ("yes", "převést také|convert too")], "no"),
        pick("Poznámky řečníka|Speaker notes", &[("none", "nepřidávat|leave out"), ("after", "za každý snímek|after each slide"), ("end", "na konec|at the end")], "none"),
    ], Text).with(packed).when(Button("Přečíst|Read")).saves("Uložit PDF|Save PDF").tags("pptx prezentace snímky slides převést pdf").note("Každý snímek je jedna stránka. Text, obrázky, tvary, tabulky a pozadí zůstanou na svém místě. Grafy, stíny a animace se nekreslí a přehled řekne, na kterém snímku chybí.|Each slide is one page. Text, pictures, shapes, tables and backgrounds stay in their place. Charts, shadows and animations are not drawn, the summary says on which slide they are missing."),
    Item::new(SheetPdf, "office", SHEETS, "Excel do PDF|Excel to PDF", &[file("Sešit|Workbook", BOOK, "/example.xlsx"), line("List, prázdné jsou všechny|Sheet, empty are all", "").maybe()], Text).lines().when(Button("Přečíst|Read")).saves("Uložit PDF|Save PDF").tags("xlsx tabulka tisk pdf"),
    Item::new(Notebook, "office", DOCS, "Sešit Jupyter na Markdown|Jupyter notebook to Markdown", &[text("Obsah souboru .ipynb|Content of the .ipynb file", 6, "{\"cells\":[{\"cell_type\":\"markdown\",\"source\":[\"# A\"]}]}")], Text).tags("ipynb python"),
    Item::new(CreateDoc, "office", MAKE, "Word z textu|Word from text", &[text("Text, nadpis začíná #|Text, a heading starts with #", 8, "# Příběh\nŽluťoučký kůň")], Picture).saves("Uložit dokument Word|Save the Word document").tags("docx word markdown"),
    Item::new(Pdf, "office", MAKE, "PDF z textu|PDF from text", &[text("Text", 8, "Žluťoučký kůň")], Picture).saves("Uložit PDF|Save PDF").tags("pdf vytvořit"),
    Item::new(PdfMd, "office", MAKE, "PDF z Markdownu|PDF from Markdown", &[text("Markdown", 8, "# Nadpis\n**Text**")], Picture).saves("Uložit PDF|Save PDF").tags("pdf md"),
    Item::new(PdfHtml, "office", MAKE, "PDF z HTML|PDF from HTML", &[text("HTML", 8, "<p>Ahoj</p>").maybe(), file("Nebo soubor se stránkou|Or a file with the page", &["html", "htm"], "").maybe()], Picture).with(packed).saves("Uložit PDF|Save PDF").tags("pdf web").note("Převede text, nadpisy, seznamy, tabulky, odkazy a obrázky, které jsou ve stránce nebo vedle ní. Barvy a rozložení z CSS ne.|Converts text, headings, lists, tables, links and pictures that are in the page or next to it. Not colours and layout from CSS."),
    Item::new(Merge, "office", MAKE, "Hromadné dopisy|Mail merge", &[
        text("Dopis, {{sloupec}} se nahradí|Letter, {{column}} is replaced", 6, "Dobrý den, {{name}}"), text("Příjemci, tabulka CSV|Recipients, a CSV table", 5, "name;id\nEva;1"),
    ], Text).with(|v| format!("{}\n---\n{}", one(&v[0]).trim_end(), one(&v[1]))).tags("korespondence šablona merge"),
    Item::new(Email, "mail", MAIL, "Přečíst e-mail|Read an email", &[file("Soubor EML nebo MSG|EML or MSG file", LETTERS, "/example.eml")], Text).when(Button("Přečíst|Read")).tags("eml msg outlook pošta"),
    Item::new(Attachment, "mail", MAIL, "Uložit přílohu|Save an attachment", &[file("Soubor EML nebo MSG|EML or MSG file", LETTERS, "/example.eml"), num("Číslo přílohy|Attachment number", "", "1")], Text).saves("Uložit přílohu|Save the attachment").lines().when(Button("Najít|Find")).tags("eml msg outlook příloha"),
];
