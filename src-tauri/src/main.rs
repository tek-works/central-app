// No console window behind a release build on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<_> = std::env::args_os().collect();
        if args.len() == 3 && args[1] == "--start-engine" {
            std::process::exit(tekworks_lib::start_engine(args[2].as_ref()));
        }
    }

    tekworks_lib::run()
}
