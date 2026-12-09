fn main() {
    if let Err(e) = nano_browse::cli::run_from_env() {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}
