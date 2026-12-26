//! The models in `assets` are the ones that `cargo run --example models` makes.

#[allow(dead_code)]
#[path = "../examples/models.rs"]
mod models;

#[test]
fn the_models_are_the_ones_that_the_example_makes() {
    for (path, made) in models::files() {
        let there = std::fs::read(format!("../{path}")).unwrap();
        assert!(there == made, "{path}: run the example `models` again");
    }
}
