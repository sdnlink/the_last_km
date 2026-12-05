mod commands;

fn main() {
    std::process::exit(commands::cli_run_command(
        std::env::args_os().skip(1).collect(),
    ));
}
