//! Lists every action of the kit: tool, module, Czech and English name.
fn main() {
    for f in quant::kit::actions() {
        println!("{}\t{}\t{}\t{}", f.tool, f.module, f.name[0], f.name[1]);
    }
}
