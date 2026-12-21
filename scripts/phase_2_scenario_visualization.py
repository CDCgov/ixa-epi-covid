import json
import multiprocessing as mp
import os
import pickle
import shutil
import tempfile
from concurrent.futures import ThreadPoolExecutor
from datetime import date
from pathlib import Path
from typing import Any

import matplotlib.pyplot as plt
import numpy as np
import polars as pl
import requests
import seaborn as sns
from calibrationtools.calibration_results import CalibrationResults, Particle
from mrp.api import apply_dict_overrides
from scipy.stats import poisson

from ixa_epi_covid import CovidModel

def load_target_data() -> pl.DataFrame:
    input_dir = Path("input")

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
    target_hosp_data = (
        hosp_data.drop("date")
        .rename({"inpatient_beds_used_covid": "count"})
        .with_columns(
            (pl.col("count") * 50000 / 6700000).round(0).cast(pl.Float64).alias("count"),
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
    target_death_data = (
        death_data.drop("end_date")
        .rename({"new_deaths": "count"})
        .with_columns(
            (pl.col("count") * 50000 / 6700000).round(0).cast(pl.Float64).alias("count"),
            pl.lit("deaths").alias("data_type"))
    )

    target_attack_rate_data = pl.DataFrame(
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
            for df in (
                target_hosp_data,
                target_death_data,
                target_attack_rate_data,
            )
        ],
        how="vertical",
    ).sort(["data_type", "t_upper"])
    return target_data


def plot_trajectories_by_scenario(target_data: pl.DataFrame, traj_type: str, sim_dir: Path):
    """
    Plot model trajectories for each scenario, faceted by scenario.
    """
    if traj_type == "deaths":
        traj_col = "deaths"
        target_col = "count"
        sim_file = "aggregated_deaths_report.parquet"
    if traj_type == "hospitalizations":
        traj_col = "current_hospitalizations"
        target_col = "count"
        sim_file = "current_hospitalizations_report.parquet"
    n_cols = 4
    frames = []
    for folder in sim_dir.iterdir():
        print(folder)
        if not folder.is_dir():
            print(f"Skipping {folder} because it is not a directory.")
            continue
        try:
            scenario = folder.name
        except ValueError:
            continue
        particle_dir = folder / "simulations"
        print(particle_dir)
        for particle_folder in particle_dir.iterdir():
            print(particle_folder)
            if not particle_folder.is_dir():
                print(f"Skipping {particle_folder} because it is not a directory.")
                continue
            try:
                particle = int(particle_folder.name.split(".")[0])
            except ValueError:
                print("error parsing particle folder name")
                continue
            report_path = particle_folder / sim_file
            print(report_path)
            if not report_path.exists():
                continue
            frames.append(
                pl.read_parquet(report_path).with_columns(
                    pl.lit(particle).alias("particle"),
                    pl.lit(scenario).alias("scenario"),
                )
            )
    df = pl.concat(frames, how="vertical_relaxed").sort(
        ["scenario", "particle", "t_upper"]
    )
    scenarios = sorted(df["scenario"].unique().to_list())

    target_deaths = target_data.filter(pl.col("data_type") == traj_type)

    grid = sns.FacetGrid(
        df.to_pandas(),
        col="scenario",
        col_order=scenarios,
        col_wrap=n_cols,
        sharex=True,
        sharey=True,
        height=3,
        aspect=1.2,
    )
    grid.map_dataframe(
        sns.lineplot,
        x="t_upper",
        y=traj_col,
        units="particle",
        estimator=None,
        color="blue",
        alpha=0.3,
        linewidth=0.8,
    )

    # Overlay target data
    for ax in grid.axes.flatten():
        sns.lineplot(
            data=target_deaths.to_pandas(),
            x="t_upper",
            y=target_col,
            color="red",
            ax=ax,
            linewidth=2,
        )

    grid.set_titles(col_template="Scenario {col_name}")
    grid.set_axis_labels("Time", traj_type.capitalize())
    grid.figure.suptitle(f"Simulated {traj_type} by Scenario", y=1.02)
    plt.tight_layout()
    plt.show()

def plot_attack_rate_histograms_grid_by_scenario(
    target_data: pl.DataFrame, particle_count: int, bins: int = 20
):
    """
    Plot simulated attack rate histograms with rows as generations and
    columns as age groups, overlaying the observed attack rate.
    """
    n_cols = 4
    sim_dir = Path("experiments/phase2/scenarios/experiments/phase2/scenarios")
    frames = []
    for folder in sim_dir.iterdir():
        if not folder.is_dir():
            continue
        try:
            scenario = int(folder.name)
        except ValueError:
            continue
        particle_dir = folder / "projection_test" / "simulations"
        for particle_folder in particle_dir.iterdir():
            if not particle_folder.is_dir():
                continue
            try:
                particle = int(particle_folder.name.split(".")[0])
            except ValueError:
                continue
            report_path = particle_folder / "attack_rate_report.parquet"
            if not report_path.exists():
                continue
            frames.append(
                pl.read_parquet(report_path).with_columns(
                    pl.lit(particle).alias("particle"),
                    pl.lit(scenario).alias("scenario"),
                )
            )
    df = pl.concat(frames, how="vertical_relaxed").sort(
        ["scenario", "particle", "t_upper"]
    )
    scenarios = sorted(df["scenario"].unique().to_list())
    age_groups = ["Age0To39", "Age40To59", "Age60Plus"]

    fig, axes = plt.subplots(
        len(scenarios),
        len(age_groups),
        figsize=(4 * len(age_groups), 2.5 * len(scenarios)),
        sharex="col",
        squeeze=False,
    )
    for i, generation in enumerate(scenarios):
        for j, age_group in enumerate(age_groups):
            ax = axes[i, j]
            ar_vals = df.filter(
                (pl.col("generation") == generation)
                & (pl.col("age_group") == age_group)
            )["attack_rate"].to_numpy()
            sns.histplot(
                x=ar_vals,
                bins=bins,
                stat="density",
                color="orange",
                edgecolor="black",
                ax=ax,
            )
            target_value = target_data.filter(
                pl.col("data_type") == f"{age_group}AR"
            )["count"].item()
            ax.axvline(
                target_value,
                color="red",
                linestyle="--",
                linewidth=2,
                label="Observed",
            )
            if i == 0:
                ax.set_title(age_group)
            ax.set_xlabel("Attack Rate" if i == len(scenarios) - 1 else "")
            ax.set_ylabel(f"Generation {generation}\nDensity")
    axes[0, 0].legend()
    fig.suptitle("Simulated attack rates versus observed by generation")
    plt.tight_layout()
    plt.show()
    

def main():
    wd = Path("experiments", "phase2")
    results_name = "azure_diagnostics_small_pop"
    sim_dir = Path("experiments/phase2/scenarios/phase_2_parameter_test/experiments/phase2/scenarios/phase_2_parameter_test")
    target_data = load_target_data()
    plot_trajectories_by_scenario(target_data, traj_type="deaths", sim_dir=sim_dir)
    plot_trajectories_by_scenario(target_data, traj_type="hospitalizations", sim_dir=sim_dir)
    plot_attack_rate_histograms_grid_by_scenario(target_data)
    
    

if __name__ == "__main__":
    main()
