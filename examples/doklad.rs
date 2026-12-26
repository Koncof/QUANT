//! Makes a PDF from a Markdown file: `doklad <file.md> <folder>`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let plan = quant::office_files::Plan { action: quant::office_files::Action::PdfMd, text: std::fs::read_to_string(&args[0]).unwrap() };
    let save = quant::office_files::ENGINE.save.unwrap();
    println!("{}", save(&plan, false, &Default::default(), std::path::Path::new(&args[1]), "").unwrap());
}
