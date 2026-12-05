use std::path::PathBuf;

use clap::Parser;
use epimodel::{ContextParametersExt, Params, initialize_model};
use ixa::profiling::ProfilingContextExt;
use ixa::{IxaArgs, prelude::*};

#[derive(Parser, Debug)]
struct Cli {
    #[command(flatten)]
    ixa: IxaArgs,
    #[arg(long)]
    synth_population: Option<PathBuf>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    assert!(
        cli.ixa.config.is_some(),
        "No config file provided, must follow `cargo run -- --config path/to/filename.json`"
    );

    let mut context = Context::from_args(&cli.ixa)?;
    let &Params { seed, max_time, .. } = context.get_params();
    initialize_model(&mut context, seed, max_time, cli.synth_population)?;
    context.execute();
    context.write_profiling_data();
    Ok(())
}
