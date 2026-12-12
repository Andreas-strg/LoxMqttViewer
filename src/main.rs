mod app;
mod client;
mod flatten;
mod mqtt;
mod tree;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
