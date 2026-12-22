import json
import os
import pickle
from datetime import date
from pathlib import Path

import matplotlib.pyplot as plt
import numpy as np
import polars as pl
import requests
import seaborn as sns
from calibrationtools.calibration_results import CalibrationResults, Particle
from scipy.stats import Normal, poisson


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
        df = df.with_columns(
            pl.col("date").str.to_date("%Y-%m-%dT%H:%M:%S%.3f")
        )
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
            # (pl.col("count") * 50000 / 6700000).round(0).cast(pl.Float64).alias("count"),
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
            # (pl.col("count") * 50000 / 6700000).round(0).cast(pl.Float64).alias("count"),
            pl.lit("deaths").alias("data_type")
        )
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

    target_data = (
        pl.concat(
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
        )
        .sort(["data_type", "t_upper"])
        .with_columns(
            (
                pl.lit(date(2020, 1, 1))
                + pl.duration(days=pl.col("t_upper").cast(pl.Int64) - 1)
            ).alias("date")
        )
    )
    return target_data


def outputs_to_distance(deaths, hosp, ar, target_data: pl.DataFrame) -> float:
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

    ar_039 = ar.filter(pl.col("age_group") == "Age0To39").filter(
        pl.col("t_upper") == 120
    )
    ar_4059 = ar.filter(pl.col("age_group") == "Age40To59").filter(
        pl.col("t_upper") == 120
    )
    ar_60plus = ar.filter(pl.col("age_group") == "Age60Plus").filter(
        pl.col("t_upper") == 120
    )
    target_deaths = target_data.filter(pl.col("data_type") == "deaths")
    target_hosp = target_data.filter(pl.col("data_type") == "hospitalizations")
    target_ar_039 = target_data.filter(pl.col("data_type") == "Age0To39AR")
    target_ar_4059 = target_data.filter(pl.col("data_type") == "Age40To59AR")
    target_ar_60plus = target_data.filter(pl.col("data_type") == "Age60PlusAR")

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
    return float(deaths_distance + hosp_distance + ar_distance)


def load_calibration_results(calibration_dir: Path) -> CalibrationResults:
    """
    Load calibration results from a specified directory.

    Args:
        calibration_dir (Path): The path to the directory containing the calibration results.

    Returns:
        CalibrationResults: An instance of the CalibrationResults class containing the loaded results.
    """
    with open(calibration_dir / "results.pkl", "rb") as fp:
        results: CalibrationResults = pickle.load(fp)
    return results


def print_calibration_diagnostics(results: CalibrationResults):
    diagnostics = results.get_diagnostics()
    print(
        json.dumps(
            {
                k1: {
                    k2: np.format_float_positional(v2, precision=3)
                    for k2, v2 in v1.items()
                }
                for k1, v1 in diagnostics["quantiles"].items()
            },
            indent=4,
        )
    )


def plot_distance_histogram_by_generation(
    results: CalibrationResults, bins: int = 20
):
    """
    Plot a histogram of particle distances, faceted by generation.
    """
    col_wrap = len(results.acceptance_rates)
    distances = (
        pl.DataFrame(
            [
                {"generation": generation, **record}
                for generation, records in results.distance_history.items()
                for record in records
            ],
            schema={
                "generation": pl.Int64,
                "slot_id": pl.Int64,
                "distance": pl.Float64,
            },
        )
        .filter(pl.col("distance") < 500)
        .sort("generation")
    )

    grid = sns.FacetGrid(
        distances.to_pandas(),
        col="generation",
        col_wrap=col_wrap,
        sharex=False,
        sharey=False,
        height=3,
    )
    grid.map(
        sns.histplot,
        "distance",
        bins=bins,
        color="orange",
        edgecolor="black",
    )
    grid.set_titles("Generation {col_name}")
    grid.set_axis_labels("Distance", "Count")
    grid.figure.suptitle("Distance distribution by generation", y=1.02)
    plt.tight_layout()
    plt.show()


def plot_acceptance_rate_by_generation(results):
    """
    Plot the acceptance rate of particles by generation.
    """
    acceptance_rates = pl.DataFrame(
        [
            {
                "generation": generation,
                "acceptance_rate": results.acceptance_rates[generation],
            }
            for generation in range(len(results.acceptance_rates))
        ],
        schema={"generation": pl.Int64, "acceptance_rate": pl.Float64},
    ).sort("generation")

    plt.figure(figsize=(8, 5))
    sns.barplot(
        data=acceptance_rates.to_pandas(),
        x="generation",
        y="acceptance_rate",
        color="blue",
    )
    plt.title("Acceptance Rate by Generation")
    plt.xlabel("Generation")
    plt.ylabel("Acceptance Rate (log scale)")
    plt.grid(axis="y", which="both")
    plt.tight_layout()
    plt.show()


def plot_ess_by_generation(results):
    ess_vals = [
        p.ess for p in results.population_archive.values() if not p.is_empty()
    ]
    ess_vals.append(results.ess)

    ess = pl.DataFrame(
        [
            {
                "generation": generation,
                "ess": ess_vals[generation],
            }
            for generation in range(len(ess_vals))
        ],
        schema={"generation": pl.Int64, "ess": pl.Float64},
    ).sort("generation")

    plt.figure(figsize=(8, 5))
    sns.barplot(
        data=ess.to_pandas(),
        x="generation",
        y="ess",
        color="blue",
    )

    plt.title("ESS by Generation")
    plt.xlabel("Generation")
    plt.ylabel("ESS")
    plt.grid(axis="y", which="both")
    plt.tight_layout()
    plt.show()


def plot_correlation_matrix(results: CalibrationResults):
    corr = np.asarray(
        results.posterior.get_correlation_matrix(results.fitted_params)
    )
    labels = list(results.fitted_params)

    plt.figure(figsize=(8, 6))
    sns.heatmap(
        corr,
        xticklabels=labels,
        yticklabels=labels,
        annot=True,
        fmt=".2f",
        cmap="coolwarm",
        vmin=-1,
        vmax=1,
        square=True,
    )
    plt.title("Posterior Parameter Correlation Matrix")
    plt.xticks(rotation=45, ha="right")
    plt.yticks(rotation=0)
    plt.tight_layout()
    plt.show()


def plot_parameter_distributions_by_generation(
    results: CalibrationResults, bins: int = 20
):
    """
    Plot histograms of fitted parameters, with one row per parameter and
    one column per generation.
    """
    num_generations = len(results.acceptance_rates)
    particles_by_generation = {
        generation: archive.particles
        for generation, archive in results.population_archive.items()
    }
    particles_by_generation[num_generations - 1] = (
        results.posterior_particles.particles
    )

    params = list(results.fitted_params)
    generations = sorted(particles_by_generation.keys())

    # Locate prior for each parameter and compute its density over the
    # observed range of values across all generations.
    priors_by_param = {prior.param: prior for prior in results.priors.priors}
    missing = [param for param in params if param not in priors_by_param]
    if missing:
        raise ValueError(f"Could not find priors for {missing}")

    prior_curves = {}
    for param in params:
        all_vals = [
            p[param]
            for generation in generations
            for p in particles_by_generation[generation]
        ]
        min_val, max_val = min(all_vals), max(all_vals)
        pad = 0.05 * (max_val - min_val) if max_val > min_val else 1.0
        eval_points = np.linspace(min_val - pad, max_val + pad, 200)
        density_vals = [
            priors_by_param[param].probability_density(Particle({param: v}))
            for v in eval_points
        ]
        prior_curves[param] = (eval_points, density_vals)

    records = [
        {"generation": generation, "parameter": param, "value": p[param]}
        for generation in generations
        for p in particles_by_generation[generation]
        for param in params
    ]
    df = pl.DataFrame(
        records,
        schema={
            "generation": pl.Int64,
            "parameter": pl.String,
            "value": pl.Float64,
        },
    )

    grid = sns.FacetGrid(
        df.to_pandas(),
        row="parameter",
        col="generation",
        row_order=params,
        col_order=generations,
        sharex="row",
        sharey=False,
        height=2.5,
        aspect=1.2,
        margin_titles=True,
    )
    grid.map(
        sns.histplot,
        "value",
        bins=bins,
        stat="density",
        color="orange",
        edgecolor="black",
    )

    # Overlay the prior density on every subplot
    for i, param in enumerate(params):
        eval_points, density_vals = prior_curves[param]
        for j, _ in enumerate(generations):
            ax = grid.axes[i, j]
            ax.plot(
                eval_points,
                density_vals,
                color="blue",
                linewidth=1.5,
                label="Prior",
            )

    grid.axes[0, 0].legend()
    grid.set_titles(
        row_template="{row_name}", col_template="Generation {col_name}"
    )
    for param, text in zip(params, grid._margin_titles_texts):
        text.set_text(param.replace(".", "\n"))
        text.set_rotation(0)
        text.set_va("center")
    grid.set_axis_labels("Value", "Density")
    grid.figure.suptitle(
        "Parameter distributions by generation compared to prior", y=1.02
    )
    plt.tight_layout()
    plt.show()


def plot_trajectories_by_generation(
    results: CalibrationResults,
    target_data: pl.DataFrame,
    traj_type: str,
    particle_count: int,
    sim_dir: Path,
):
    """
    Plot model trajectories for each generation, faceted by generation.
    """
    if traj_type == "deaths":
        traj_col = "deaths"
        target_col = "count"
        sim_file = "aggregated_deaths_report.parquet"
    if traj_type == "hospitalizations":
        traj_col = "current_hospitalizations"
        target_col = "count"
        sim_file = "current_hospitalizations_report.parquet"
    n_cols = len(results.acceptance_rates)
    frames = []
    for folder in sim_dir.iterdir():
        if not folder.is_dir():
            continue
        try:
            particle = int(folder.name.split(".")[0])
        except ValueError:
            continue
        report_path = folder / sim_file
        if not report_path.exists():
            continue
        frames.append(
            pl.read_parquet(report_path).with_columns(
                pl.lit(particle).alias("particle"),
                pl.lit(particle // particle_count).alias("generation"),
            )
        )

    df = pl.concat(frames, how="vertical_relaxed").sort(
        ["generation", "particle", "t_upper"]
    )
    generations = sorted(df["generation"].unique().to_list())

    target_deaths = target_data.filter(pl.col("data_type") == traj_type)

    grid = sns.FacetGrid(
        df.to_pandas(),
        col="generation",
        col_order=generations,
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

    grid.set_titles(col_template="Generation {col_name}")
    grid.set_axis_labels("Time", traj_type.capitalize())
    grid.figure.suptitle(f"Simulated {traj_type} by generation", y=1.02)
    plt.tight_layout()
    plt.show()


def plot_trajectory_quantiles_by_generation(
    results: CalibrationResults,
    target_data: pl.DataFrame,
    traj_type: str,
    particle_count: int,
    sim_dir: Path,
):
    """
    Plot model trajectory quantiles for each generation, faceted by generation.
    """
    if traj_type == "deaths":
        traj_col = "deaths"
        target_col = "count"
        sim_file = "aggregated_deaths_report.parquet"
    if traj_type == "hospitalizations":
        traj_col = "current_hospitalizations"
        target_col = "count"
        sim_file = "current_hospitalizations_report.parquet"

    frames = []
    for folder in sim_dir.iterdir():
        if not folder.is_dir():
            continue
        try:
            particle = int(folder.name.split(".")[0])
        except ValueError:
            continue
        report_path = folder / sim_file
        if not report_path.exists():
            continue
        frames.append(
            pl.read_parquet(report_path).with_columns(
                pl.lit(particle).alias("particle"),
                pl.lit(particle // particle_count).alias("generation"),
            )
        )

    df = pl.concat(frames, how="vertical_relaxed").sort(
        ["generation", "particle", "t_upper"]
    )
    generations = sorted(df["generation"].unique().to_list())

    target_deaths = target_data.filter(pl.col("data_type") == traj_type)

    grid = sns.FacetGrid(
        df.to_pandas(),
        col="generation",
        col_order=generations,
        col_wrap=len(generations),
        sharex=True,
        sharey=True,
        height=3,
        aspect=1.2,
    )

    quantiles_df = (
        df.group_by(["generation", "t_upper"])
        .agg(
            pl.col(traj_col).quantile(0.05).alias("q05"),
            pl.col(traj_col).quantile(0.25).alias("q25"),
            pl.col(traj_col).median().alias("median"),
            pl.col(traj_col).quantile(0.75).alias("q75"),
            pl.col(traj_col).quantile(0.95).alias("q95"),
        )
        .sort(["generation", "t_upper"])
    )

    for ax, generation in zip(grid.axes.flatten(), generations):
        q = quantiles_df.filter(pl.col("generation") == generation)
        t = q["t_upper"].to_numpy()
        ax.fill_between(
            t,
            q["q05"].to_numpy(),
            q["q95"].to_numpy(),
            color="blue",
            alpha=0.15,
            label="5-95%",
        )
        ax.fill_between(
            t,
            q["q25"].to_numpy(),
            q["q75"].to_numpy(),
            color="blue",
            alpha=0.3,
            label="25-75%",
        )
        ax.plot(
            t,
            q["median"].to_numpy(),
            color="navy",
            linewidth=1.5,
            label="Median",
        )

    for i, ax in enumerate(grid.axes.flatten()):
        if i == 0:
            ax.legend()
        elif ax.get_legend() is not None:
            ax.get_legend().remove()

    # Overlay target data
    for ax in grid.axes.flatten():
        sns.lineplot(
            data=target_deaths.to_pandas(),
            x="t_upper",
            y=target_col,
            color="red",
            ax=ax,
            linewidth=2,
            legend=False,
        )

    grid.set_titles(col_template="Generation {col_name}")
    grid.set_axis_labels("Time", traj_type.capitalize())
    grid.figure.suptitle(
        f"Simulated {traj_type} by generation versus observed {traj_type}",
        y=1.02,
    )
    plt.tight_layout()
    plt.show()


def plot_attack_rate_histograms_grid_by_generation(
    results: CalibrationResults,
    target_data: pl.DataFrame,
    particle_count: int,
    sim_dir: Path,
    bins: int = 20,
):
    """
    Plot simulated attack rate histograms with rows as generations and
    columns as age groups, overlaying the observed attack rate.
    """
    frames = []
    for folder in sim_dir.iterdir():
        if not folder.is_dir():
            continue
        try:
            particle = int(folder.name.split(".")[0])
        except ValueError:
            continue
        report_path = folder / "attack_rate_report.parquet"
        if not report_path.exists():
            continue
        frames.append(
            pl.read_parquet(report_path).with_columns(
                pl.lit(particle).alias("particle"),
                pl.lit(particle // particle_count).alias("generation"),
            )
        )

    df = (
        pl.concat(frames, how="vertical_relaxed")
        .filter(pl.col("t_upper") == 120.0)
        .sort(["generation", "particle"])
    )
    generations = sorted(df["generation"].unique().to_list())
    age_groups = ["Age0To39", "Age40To59", "Age60Plus"]

    fig, axes = plt.subplots(
        len(generations),
        len(age_groups),
        figsize=(4 * len(age_groups), 2.5 * len(generations)),
        sharex="col",
        squeeze=False,
    )
    for i, generation in enumerate(generations):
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
            target_value_lower = target_data.filter(
                pl.col("data_type") == f"{age_group}AR"
            )["lower"].item()
            target_value_upper = target_data.filter(
                pl.col("data_type") == f"{age_group}AR"
            )["upper"].item()
            # ax.axvline(
            #     target_value,
            #     color="red",
            #     linestyle="--",
            #     linewidth=2,
            #     label="Observed",
            # )

            sigma = (target_value_upper - target_value_lower) / 3.92
            x_min = min(ar_vals.min(), target_value - 4 * sigma)
            x_max = max(ar_vals.max(), target_value + 4 * sigma)
            x_grid = np.linspace(x_min, x_max, 400)
            ax.plot(
                x_grid,
                Normal(mu=target_value, sigma=sigma).pdf(x_grid),
                color="red",
                linewidth=2,
                label="Assumed distribution of target seroprevalence data",
            )
            if i == 0:
                ax.set_title(age_group)
            ax.set_xlabel("Attack Rate" if i == len(generations) - 1 else "")
            ax.set_ylabel(f"Generation {generation}\nDensity")
    handles, labels = axes[0, 0].get_legend_handles_labels()
    fig.legend(handles, labels, loc="upper center", bbox_to_anchor=(0.5, 0))
    fig.suptitle(
        "Simulated attack rates by generation versus assumed distribution of target seroprevalence data"
    )
    plt.tight_layout(rect=(0, 0.08, 1, 0.96))
    plt.show()


def plot_target_data(target_data: pl.DataFrame):
    """
    Plot the target data for hospitalizations, deaths, and attack rates.
    """
    # Plot hospitalizations

    hosp_data = target_data.filter(pl.col("data_type") == "hospitalizations")
    plt.figure(figsize=(8, 4))
    sns.lineplot(
        data=hosp_data.to_pandas(),
        x="date",
        y="count",
        color="blue",
    )
    plt.title("Daily Current Hospitalizations")
    plt.xlabel("Date")
    plt.xticks(rotation=45)
    plt.ylabel("Count")
    plt.tight_layout()
    plt.show()

    # Plot deaths
    death_data = target_data.filter(pl.col("data_type") == "deaths")
    plt.figure(figsize=(8, 4))
    sns.lineplot(
        data=death_data.to_pandas(),
        x="date",
        y="count",
        color="red",
    )
    plt.title("Weekly Incident Deaths")
    plt.xlabel("Date")
    plt.xticks(rotation=45)
    plt.ylabel("Count")
    plt.tight_layout()
    plt.show()

    # Plot attack rates
    ar_data = target_data.filter(pl.col("data_type").str.contains("AR"))
    plt.figure(figsize=(8, 4))
    sns.barplot(
        data=ar_data.to_pandas(),
        x="data_type",
        y="count",
        color="green",
    )
    plt.title("Target Attack Rates")
    plt.xlabel("Age Group")
    plt.ylabel("Attack Rate")
    plt.tight_layout()
    plt.show()


def main():
    wd = Path("experiments", "phase2")
    results_name = "phase_2_final_v1"

    calibration_dir = wd / "calibration" / results_name
    sim_dir = Path(
        "experiments/phase2/calibration/phase_2_final_v1/experiments/phase2/calibration/phase_2_final_v1/simulations"
    )
    results = load_calibration_results(calibration_dir)
    target_data = load_target_data()
    # plot_target_data(target_data)
    plot_acceptance_rate_by_generation(results)
    plot_ess_by_generation(results)
    plot_distance_histogram_by_generation(results)
    plot_parameter_distributions_by_generation(results)
    plot_trajectories_by_generation(
        results,
        target_data,
        traj_type="deaths",
        particle_count=500,
        sim_dir=sim_dir,
    )
    plot_trajectories_by_generation(
        results,
        target_data,
        traj_type="hospitalizations",
        particle_count=500,
        sim_dir=sim_dir,
    )
    plot_trajectory_quantiles_by_generation(
        results,
        target_data,
        traj_type="deaths",
        particle_count=500,
        sim_dir=sim_dir,
    )
    plot_trajectory_quantiles_by_generation(
        results,
        target_data,
        traj_type="hospitalizations",
        particle_count=500,
        sim_dir=sim_dir,
    )
    plot_attack_rate_histograms_grid_by_generation(
        results, target_data, particle_count=500, sim_dir=sim_dir
    )
    plot_correlation_matrix(results)


if __name__ == "__main__":
    main()
