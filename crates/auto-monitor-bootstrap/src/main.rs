#[cfg(target_os = "linux")]
mod linux;

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
    #[cfg(not(target_os = "linux"))]
    {
        eprintln!("The self-extracting runtime is for Linux; use the native desktop package on this platform.");
        std::process::exit(2);
    }
}
