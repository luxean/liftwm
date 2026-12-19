mod config;
mod desktop;
mod layout;
mod protocol;
mod river;

fn main() -> anyhow::Result<()> {
    let (config, updates) = config::load_and_watch(config::path()?)?;
    river::run(config, updates)
}
