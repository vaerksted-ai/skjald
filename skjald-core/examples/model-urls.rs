//! Prints every address the app downloads models from, one per line, in upstream form.
//! `scripts/mirror-models.sh` reads this, so the mirror holds exactly what the app asks for.
//!
//!     cargo run -q -p skjald-core --example model-urls
fn main() {
    for url in skjald_core::mirror::all_model_urls() {
        println!("{url}");
    }
}
