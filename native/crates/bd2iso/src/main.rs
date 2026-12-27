#![windows_subsystem = "windows"]
mod app;
mod cli;
mod i18n;
mod ui;
mod win32;

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args
        .first()
        .is_some_and(|arg| arg.to_string_lossy().starts_with("--"))
    {
        std::process::exit(cli::dispatch(&args))
    }
    app::run(args.first().map(std::path::PathBuf::from));
}
