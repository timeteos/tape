fn main() {
    let app = tape_app::AppShell::new();
    println!("{}", tape_ui::boot_message(&app));
}

