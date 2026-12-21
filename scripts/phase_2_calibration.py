import argparse
import json
import os
import pickle
import shutil
import timeit
import warnings
from datetime import date
from pathlib import Path

import create_synthetic_population.run as create_synthetic_population
import numpy as np
import polars as pl
import requests
from calibrationtools import (
    ABCSampler,
    AdaptMultivariateNormalVariance,
    IndependentKernels,
    MultivariateNormalKernel,
    Particle,
    SeedKernel,
)
from dotenv import load_dotenv
from particle_reader import ParticleReader
from requests.exceptions import HTTPError
from scipy.stats import poisson
from us import states

from ixa_epi_covid import (
    CovidModel,
    CovidModelConfig,
    update_epimodel_output_dir,
)

input_dir = Path("input")
output_dir = Path("output")

HOSPITALIZATION_API_URL = "https://healthdata.gov/resource/g62h-syeh.json"

TARGET_DATA_END_DATE = date(2020, 5, 5)


def apply_dtypes(df, dtypes):
    """
    Cast dataframe columns using a dtype dictionary.
    """
    casts = [
        pl.col(column).cast(dtype, strict=False)
        for column, dtype in dtypes.items()
        if column in df.columns
    ]
    return df.with_columns(casts) if casts else df


def load_hospitalization_data():
    """
    Load hospitalization data from the CDC API.
    """
    params = {
        "$where": "state = 'IN'",
        "$select": "state,date,inpatient_beds_used_covid",
        "$limit": 50000,
    }
    headers = {"User-Agent": "Mozilla/5.0 (compatible; ixa-epi-covid)"}
    app_token = os.getenv("SOCRATA_APP_TOKEN")
    if app_token:
        headers["X-App-Token"] = app_token
    response = requests.get(
        HOSPITALIZATION_API_URL, params=params, headers=headers, timeout=60
    )
    response.raise_for_status()
    df = pl.DataFrame(response.json())
    HOSPITALIZATION_DTYPES = {
        "state": pl.String,
        "date": pl.String,
        **{
            column: pl.Float64
            for column in df.columns
            if column not in {"state", "date"}
        },
    }

    df = apply_dtypes(df, HOSPITALIZATION_DTYPES)
    df = df.with_columns(pl.col("date").str.to_date("%Y-%m-%dT%H:%M:%S%.3f"))
    return df


# -----------------------
# Hospitalization data
hosp_data = (
    load_hospitalization_data()
    .filter(pl.col("state") == "IN")
    .select(["date", "inpatient_beds_used_covid"])
    .with_columns(pl.col("date").cast(pl.Date))
    .filter(pl.col("date") <= pl.lit(TARGET_DATA_END_DATE))
    .with_columns(
        (pl.col("date") - pl.lit(date(2020, 1, 1)))
        .dt.total_days()
        .cast(pl.Float64)
        .alias("t_upper"),
        pl.col("inpatient_beds_used_covid")
        .cast(pl.Float64)
        .alias("inpatient_beds_used_covid"),
    )
    .sort("t_upper")
)
hosp_data = (
    hosp_data.drop("date")
    .rename({"inpatient_beds_used_covid": "count"})
    .with_columns(
        pl.lit("hospitalizations").alias("data_type")
        )
)

death_data = (
    pl.read_csv(
        input_dir / "COVID_Deaths_Data.csv",
        try_parse_dates=True,
        infer_schema=False,
    )
    .filter(pl.col("state") == "IN")
    .select(["end_date", "new_deaths"])
    .with_columns(
        pl.col("end_date").str.strptime(pl.Date, "%m/%d/%Y"),
        pl.col("new_deaths").cast(pl.Float64).alias("new_deaths"),
    )
    .filter(pl.col("end_date") <= pl.lit(TARGET_DATA_END_DATE))
    .with_columns(
        (pl.col("end_date") - pl.lit(date(2020, 1, 1)))
        .dt.total_days()
        .cast(pl.Float64)
        .alias("t_upper"),
    )
    .sort("t_upper")
)
death_data = (
    death_data.drop("end_date")
    .rename({"new_deaths": "count"})
    .with_columns(
        pl.lit("deaths").alias("data_type"),
    )
)

attack_rate_data = pl.DataFrame(
    {
        "t_upper": [120.0, 120.0, 120.0],
        "count": [0.0305, 0.0314, 0.0165],
        "lower": [0.019, 0.019, 0.01],
        "upper": [0.043, 0.05, 0.024],
        "data_type": ["Age0To39AR", "Age40To59AR", "Age60PlusAR"],
    },
    schema={
        "t_upper": pl.Float64,
        "count": pl.Float64,
        "lower": pl.Float64,
        "upper": pl.Float64,
        "data_type": pl.String,
    },
)

target_data = pl.concat(
    [
        df.select(
            pl.col("t_upper").cast(pl.Float64),
            pl.col("count").cast(pl.Float64),
            pl.col("data_type").cast(pl.String),
            pl.col("lower").cast(pl.Float64)
            if "lower" in df.columns
            else pl.lit(None).cast(pl.Float64).alias("lower"),
            pl.col("upper").cast(pl.Float64)
            if "upper" in df.columns
            else pl.lit(None).cast(pl.Float64).alias("upper"),
        )
        for df in (hosp_data, death_data, attack_rate_data)
    ],
    how="vertical",
).sort(["data_type", "t_upper"])

# Run-specific parameters declaration ------------------------------------------------------
TARGET_DATA = target_data


def get_synth_pop_file(config: CovidModelConfig) -> str:
    """
    Obtain the file name of the synthetic population to be used during the calibration routine
    Create the file if it does not exist or throw an error if the file cannot be created

    Args:
        config: CovidModelConfig - configuration dictionary object that contains information on how to build the syntehtic population file or source it from the dotenv file
        default_population_size_dev: str - string cast version of the population size int to be used in the case of generating a toy synthetic population file using `create_synthetic_population`
    Raises:
        FileNotFoundError: if the synthetic population file specified by the dotenv file cannot be found
        HTTPError: if there are http issues with loading the census data, the year is first dropped in an attempt to create the synthetic data
    """

    load_dotenv()
    synth_pop_file_env = os.getenv("SYNTH_POP_FILE")

    if synth_pop_file_env:
        print(
            f"Using the synth population file specified in environment variable SYNTH_POP_FILE: {synth_pop_file_env}"
        )
        if os.path.exists(synth_pop_file_env):
            filename = os.path.basename(synth_pop_file_env)
            local_synth_pop_file = Path(
                "experiments", "phase2", "input", filename
            )
            if not local_synth_pop_file.exists() and synth_pop_file_env != str(
                local_synth_pop_file
            ):
                os.makedirs(local_synth_pop_file.parent, exist_ok=True)
                shutil.copyfile(synth_pop_file_env, local_synth_pop_file)
        else:
            raise FileNotFoundError(
                f"Synth population file specified in environment variable SYNTH_POP_FILE not found at path: {synth_pop_file_env}"
            )
        return str(local_synth_pop_file)
    else:
        raise FileNotFoundError(
            "No synthetic population file specified. Set the SYNTH_POP_FILE environment variable in the .env file to a valid synthetic population file path."
        )


def main(
    config_file: str | Path,
    output_dir: str | Path,
    max_workers: int = 10,
    default_population_size_dev: str = "50_000",
):
    # Load environment files, defaults, and setup configurations ---------------------
    config = CovidModelConfig(
        config_file=config_file,
        target_data=TARGET_DATA,
    )

    # Update ixa overrides ----------------------------------------------
    # Users may specify a SYNTH_POP_FILE of their choosing in the .env file, which will then be copied into the local repo input path for running
    # Otherwise, the default population file is used, and can be created automatically using the create_synthetic_population package if it does not already exist at the specified path
    ixa_overrides = {}

    synth_pop_file = get_synth_pop_file(config)
    ixa_overrides.update({"synth_population_file": synth_pop_file})

    config.update_ixa_params(ixa_overrides)
    # Generate MRP defaults ------------------------------------
    mrp_defaults = config.get_mrp_defaults_for_output(
        output_dir,
        outputs_to_read=[
            "aggregated_deaths_report",
            "current_hospitalizations_report",
            "attack_rate_report",
        ],
    )
    # Make the output directory -----------------------------------------------------------------
    # Use the default output directory in config inputs as the base output directory for all outputs
    # Create the output directory, handling the case where it already exists based on the force_overwrite flag
    if os.path.exists(output_dir):
        if config.force_overwrite:
            shutil.rmtree(str(output_dir))
        else:
            raise FileExistsError(
                f"Output directory {output_dir} already exists and force_overwrite is set to False."
            )

    Path(output_dir).mkdir(parents=True, exist_ok=False)

    # Create the priors and perturbation kernels -----------------------------------------------

    with open(config.priors_file, "r") as f:
        priors = json.load(f)

    P: dict[dict, dict] = priors
    K = IndependentKernels(
        [
            MultivariateNormalKernel(list(P["priors"].keys())),
            SeedKernel("seed"),
        ]
    )

    # Model Particle Reader setup -------------------------------------------------------------

    reader = ParticleReader(
        particle_param_names=list(P["priors"].keys()) + ["seed"],
        default_params=mrp_defaults,
    )

    def particles_to_params(
        particle: Particle, reader: ParticleReader = reader
    ):
        particle_params = reader.read_particle(particle=particle)
        # Make particle-specific output directory and update the output path in the parameters accordingly
        simulations_dir = Path(
            particle_params["config_inputs"]["output_dir"], "simulations"
        )
        # Count existing directories in simulations_dir
        if not simulations_dir.exists():
            dir_count = 0
        else:
            dir_count = len(os.walk(simulations_dir).__next__()[1])
        output_dir = Path(
            simulations_dir,
            ".".join(
                [
                    str(dir_count),
                    str(
                        particle_params["ixa_inputs"]["epimodel.GlobalParams"][
                            "seed"
                        ]
                    ),
                ]
            ),
        )
        output_dir.mkdir(parents=True, exist_ok=False)

        updated_params = update_epimodel_output_dir(
            particle_params, output_dir
        )
        return updated_params

    # Define the distance function ----------------------------------------------------------------

    def outputs_to_distance(
        model_output: dict[str, pl.DataFrame], target_data: pl.DataFrame
    ) -> float:
        """
        Calculates the weighted error between current hospitalizations, weekly incident deaths, and cumulative age-specific attack rates.

        Args:
            model_output (dict[str, pl.DataFrame]): A dictionary containing the model outputs as Polars DataFrames.
            target_data (pl.DataFrame): The observed current hospitalizations, weekly incident deaths and age-specific attack rates.
        Returns:
            float: The calculated distance.
        """

        def poisson_lhood(model, data):
            return -poisson.logpmf(data, model + 1e-6)

        deaths = model_output["aggregated_deaths_report"]
        print(model_output)
        hosp = model_output["current_hospitalizations_report"]
        ar_039 = (
            model_output["attack_rate_report"]
            .filter(pl.col("age_group") == "Age0To39")
            .filter(pl.col("t_upper") == 120)
        )
        ar_4059 = (
            model_output["attack_rate_report"]
            .filter(pl.col("age_group") == "Age40To59")
            .filter(pl.col("t_upper") == 120)
        )
        ar_60plus = (
            model_output["attack_rate_report"]
            .filter(pl.col("age_group") == "Age60Plus")
            .filter(pl.col("t_upper") == 120)
        )
        target_deaths = target_data.filter(pl.col("data_type") == "deaths")
        target_hosp = target_data.filter(
            pl.col("data_type") == "hospitalizations"
        )
        target_ar_039 = target_data.filter(pl.col("data_type") == "Age0To39AR")
        target_ar_4059 = target_data.filter(
            pl.col("data_type") == "Age40To59AR"
        )
        target_ar_60plus = target_data.filter(
            pl.col("data_type") == "Age60PlusAR"
        )

        joint_deaths = (
            deaths.select(pl.col(["t_upper", "deaths"]))
            .join(
                target_deaths.select(pl.col(["t_upper", "count"])),
                on="t_upper",
                how="right",
            )
            .with_columns(pl.col("deaths").fill_null(strategy="zero"))
            .with_columns(
                pl.struct(["deaths", "count"])
                .map_elements(
                    lambda x: poisson_lhood(x["deaths"], x["count"]),
                    return_dtype=pl.Float64,
                )
                .alias("negloglikelihood")
            )
        )
        print(joint_deaths)
        joint_hosp = (
            hosp.select(pl.col(["t_upper", "current_hospitalizations"]))
            .join(
                target_hosp.select(pl.col(["t_upper", "count"])),
                on="t_upper",
                how="right",
            )
            .with_columns(
                pl.col("current_hospitalizations").fill_null(strategy="zero")
            )
            .with_columns(
                pl.struct(["current_hospitalizations", "count"])
                .map_elements(
                    lambda x: poisson_lhood(
                        x["current_hospitalizations"], x["count"]
                    ),
                    return_dtype=pl.Float64,
                )
                .alias("negloglikelihood")
            )
        )
        print(joint_hosp)
        def ar_difference(
            model_ar: pl.DataFrame, target_ar: pl.DataFrame
        ) -> float:
            model_value = (
                model_ar.select(pl.col("attack_rate")).item()
                if model_ar.height > 0
                else 0.0
            )
            target_lower = target_ar.select(pl.col("lower")).item()
            target_upper = target_ar.select(pl.col("upper")).item()
            sigma = (target_upper - target_lower) / 3.92
            target_value = target_ar.select(pl.col("count")).item()
            return float(((model_value - target_value) ** 2) / (2 * sigma**2))

        ar_diff_039 = ar_difference(ar_039, target_ar_039)
        ar_diff_4059 = ar_difference(ar_4059, target_ar_4059)
        ar_diff_60plus = ar_difference(ar_60plus, target_ar_60plus)
        ar_distance = ar_diff_039 + ar_diff_4059 + ar_diff_60plus

        deaths_distance = joint_deaths["negloglikelihood"].mean()
        hosp_distance = joint_hosp["negloglikelihood"].mean()
        print(
            f"Deaths distance: {deaths_distance}, Hospitalizations distance: {hosp_distance}, Attack rate distance: {ar_distance}"
        )
        return float(deaths_distance + hosp_distance + ar_distance)

    # Initialize the model calibration routine -------------------------------------------------------

    model = CovidModel()

    sampler = ABCSampler(
        generation_particle_count=config.generation_particle_count,
        tolerance_values=config.tolerance_values,
        priors=P,
        perturbation_kernel=K,
        particles_to_params=particles_to_params,
        variance_adapter=AdaptMultivariateNormalVariance(),
        outputs_to_distance=outputs_to_distance,
        target_data=config.target_data,
        model_runner=model,
        entropy=0x2D845A9183A835EC4A777F6C7403A6D0,
    )

    # Execute the sampler ----------------------------------------------------------------------
    start = timeit.default_timer()  # Start the timer
    with warnings.catch_warnings() as _:
        warnings.simplefilter("ignore", category=UserWarning)
        results = sampler.run_parallel(max_workers=max_workers)
    finish = timeit.default_timer()  # Stop the timer
    print(f"Calibration completed in {finish - start:.2f} seconds.")
    print(results)

    # Save results and print diagnostics ---------------------------------------------------------
    diagnostics = results.get_diagnostics()

    print("\nQuantiles for each parameter:")
    print(
        json.dumps(
            {
                k1: {k2: float(v2) for k2, v2 in v1.items()}
                for k1, v1 in diagnostics["quantiles"].items()
            },
            indent=4,
        )
    )

    print("\nCorrelation matrix:")
    print(diagnostics["correlation_matrix"])

    with open(
        Path(output_dir, "results.pkl"),
        "wb",
    ) as fp:
        pickle.dump(results, fp)
    with open(
        Path(output_dir, "config.pkl"),
        "wb",
    ) as fp:
        pickle.dump(config, fp)


parser = argparse.ArgumentParser(
    description="Run phase 2 calibration for ixa-epi-covid."
)
parser.add_argument(
    "--config_file",
    "-c",
    type=str,
    help="Path to the configuration file for phase 2 calibration.",
)
parser.add_argument(
    "--output-dir",
    "-o",
    type=str,
    default="experiments/phase2/calibration/output",
    help="Path to the output directory where results will be saved.",
)
parser.add_argument(
    "--max-workers",
    type=int,
    default=2,
    help="The maximum number of worker processes to use for parallel execution.",
)
# uv run cargo build -r
# uv run python ./scripts/phase_2_calibration.py -c ./experiments/phase2/input/prod-smc-config.yaml -o ./experiments/phase2/calibration/test --max-workers 2


if __name__ == "__main__":
    args = parser.parse_args()
    main(
        config_file=args.config_file,
        output_dir=args.output_dir,
        max_workers=args.max_workers,
    )
