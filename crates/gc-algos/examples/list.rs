//! List of effects: `cargo run -p gc-algos --example list` → id \t category \t name \t description \t controls.
fn main() {
    for e in gc_algos::all() {
        let m = e.meta();
        let c: Vec<String> = m
            .controls
            .iter()
            .map(|c| format!("{}={}", c.id, c.label))
            .collect();
        println!(
            "{}\t{:?}\t{}\t{}\t{}",
            m.id,
            m.category,
            m.name,
            m.description,
            c.join(", ")
        );
    }
}
