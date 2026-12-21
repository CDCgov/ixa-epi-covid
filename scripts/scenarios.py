from datetime import date
import json
from pathlib import Path
import random
import subprocess

import numpy as np
import polars as pl
import requests
import seaborn as sns
from matplotlib import pyplot as plt

def load_target_data():
    input_dir = Path("input")
    output_dir = Path("output")

    # HOSPITALIZATION_API_URL = (
    #     "https://data.cdc.gov/api/v3/views/ype6-idgy/query.json"
    # )


    def load_hospitalization_data():
        return (
            pl.read_csv(
                input_dir / "COVID-19 Hospitalizations.csv",
                infer_schema=False,
            )
            .filter(pl.col("state") == "IN")
            .select(["date", "inpatient_beds_used_covid"])
            .with_columns(
                pl.col("date").str.to_date("%Y/%m/%d"),
                pl.col("inpatient_beds_used_covid")
                .str.replace_all(",", "")
                .cast(pl.Float64),
            )
        )



    # -----------------------
    # Hospitalization data
    hosp_data = load_hospitalization_data().with_columns(
            (pl.col("date").cast(pl.Date) - pl.lit(date(2020, 1, 1)))
            .dt.total_days()
            .cast(pl.Float64)
            .alias("t_upper"),
            pl.col("inpatient_beds_used_covid")
            .cast(pl.Float64)
            .alias("inpatient_beds_used_covid"),
        ).sort("t_upper")
    hosp_data = (
        hosp_data.drop("date")
        .rename({"inpatient_beds_used_covid": "count"})
        .with_columns(pl.lit("hospitalizations").alias("data_type"))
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
            (
                pl.col("end_date").str.strptime(pl.Date, "%m/%d/%Y")
                - pl.lit(date(2020, 1, 1))
            )
            .dt.total_days()
            .cast(pl.Float64)
            .alias("t_upper"),
            pl.col("new_deaths").cast(pl.Float64).alias("new_deaths"),
        )
        .sort("t_upper")
    )
    death_data = (
        death_data.drop("end_date")
        .rename({"new_deaths": "count"})
        .with_columns(pl.lit("deaths").alias("data_type"))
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
    ).sort(["data_type", "t_upper"]).filter(pl.col("t_upper")<365).with_columns(
        (pl.col("count") / 6.7).alias("count"),
        (pl.col("t_upper") - 60).alias("t_upper"),
    ).filter(pl.col("t_upper") >= 0)
    return target_data


scenarios = [
    "No MR Summer; NoInterventions Summer",
    "No MR Summer; Interventions Summer",
    "MR Summer; NoInterventions Summer",
    "MR Summer; Interventions Summer",
    "No MR Winter; NoInterventions Winter",
    "No MR Winter; Interventions Winter",
    "MR Winter; NoInterventions Winter",
    "MR Winter; Interventions Winter",
]

hospitalizations = []
attack_rate = []
deaths = []
seeds = [random.randint(1, 10000) for _ in range(1)]
for i in range(5, 9):
    for seed in seeds:
        input_path = f"experiments/scenarios/input_{i}.json"
        with open(input_path, "r", encoding="utf-8") as f:
            input_data = json.load(f)
            input_data["epimodel.GlobalParams"]["seed"] = 1234 * seed
            with open(input_path, "w", encoding="utf-8") as out_f:
                json.dump(input_data, out_f, indent=2)

        subprocess.run(
            [
                "target/release/ixa-epi-covid",
                "-c",
                input_path,
                "-o",
                "output",
                "-f",
            ],
        )
        hospitalizations.append(
            pl.read_csv("output/current_hospitalizations_report.csv")
            .with_columns(pl.lit(scenarios[i - 1]).alias("scenario"))
            .with_columns(pl.lit(seed).alias("seed"))
        )
        attack_rate.append(
            pl.read_csv("output/attack_rate_report.csv")
            .with_columns(pl.lit(scenarios[i - 1]).alias("scenario"))
            .with_columns(pl.lit(seed).alias("seed"))
        )
        deaths.append(
            pl.read_csv("output/aggregated_deaths_report.csv")
            .with_columns(pl.lit(scenarios[i - 1]).alias("scenario"))
            .with_columns(pl.lit(seed).alias("seed"))
        )

df_hospitalizations = pl.concat(hospitalizations)
df_attack_rate = pl.concat(attack_rate)
df_deaths = pl.concat(deaths)

scenario_order = scenarios


def summarize_over_seeds(df, group_columns, value_column):
    """Calculate mean, 10th percentile, and 90th percentile over seeds."""
    return (
        df.to_pandas()
        .groupby(group_columns, as_index=False)[value_column]
        .agg(
            mean="mean",
            p10=lambda x: x.quantile(0.10),
            p90=lambda x: x.quantile(0.90),
        )
    )


def plot_mean_with_percentile_band(
    summary,
    x_column,
    y_label,
    x_label,
    title=None,
    facet_column=None,
):
    target_data = load_target_data()
    if y_label == "Current Hospitalizations":
        target_data = target_data.filter(pl.col("data_type") == "hospitalizations")
    elif y_label in ("Deaths", "Incident Deaths"):
        target_data = target_data.filter(pl.col("data_type") == "deaths")
    else:
        target_data = target_data.clear()
    if facet_column is None:
        fig, ax = plt.subplots(figsize=(10, 6))
        axes = [(None, ax)]
    else:
        facet_values = summary[facet_column].unique()
        fig, axes_array = plt.subplots(
            1,
            len(facet_values),
            figsize=(5 * len(facet_values), 4),
            sharex=True,
            sharey=True,
            squeeze=False,
        )
        axes = list(zip(facet_values, axes_array.flat))

    colors = dict(
        zip(
            scenario_order,
            sns.color_palette("tab10", n_colors=len(scenario_order)),
        )
    )

    for facet_value, ax in axes:
        plot_data = summary

        if facet_column is not None:
            plot_data = summary[summary[facet_column] == facet_value]
            ax.set_title(str(facet_value))

        for scenario in scenario_order:
            scenario_data = plot_data[
                plot_data["scenario"] == scenario
            ].sort_values(x_column)

            if scenario_data.empty:
                continue

            x = scenario_data[x_column].to_numpy()
            mean = scenario_data["mean"].to_numpy()
            p10 = scenario_data["p10"].to_numpy()
            p90 = scenario_data["p90"].to_numpy()

            ax.plot(
                x,
                mean,
                label=scenario.replace("\n", " "),
                color=colors[scenario],
            )
            ax.fill_between(
                x,
                p10,
                p90,
                color=colors[scenario],
                alpha=0.20,
            )

        if not target_data.is_empty() and x_column in target_data.columns:
            ax.scatter(
                target_data[x_column].to_numpy(),
                target_data["count"].to_numpy(),
                label="Target data",
                color="black",
                s=20,
                zorder=3,
            )

        ax.set_xlabel(x_label)
        ax.set_ylabel(y_label)
        ax.grid(alpha=0.25)

    handles, labels = axes[0][1].get_legend_handles_labels()
    fig.legend(handles, labels, loc="lower center", ncol=4)
    if title:
        fig.suptitle(title)

    plt.tight_layout()
    plt.show()


# Hospitalizations: statistics over seeds
hospitalization_summary = summarize_over_seeds(
    df_hospitalizations,
    group_columns=["scenario", "seed", "t_upper"],
    value_column="current_hospitalizations",
)

# Aggregate the seed-level values again, excluding seed from the grouping.
hospitalization_summary = hospitalization_summary.groupby(
    ["scenario", "t_upper"], as_index=False
).agg(
    mean=("mean", "mean"),
    p10=("mean", lambda x: x.quantile(0.10)),
    p90=("mean", lambda x: x.quantile(0.90)),
)

# plot_mean_with_percentile_band(
#     hospitalization_summary,
#     x_column="t_upper",
#     y_label="Current Hospitalizations",
#     x_label="Day",
#     title="Current Hospitalizations",
# )


# Deaths: statistics over seeds
death_summary = summarize_over_seeds(
    df_deaths,
    group_columns=["scenario", "seed", "t_upper"],
    value_column="deaths",
)

death_summary = death_summary.groupby(
    ["scenario", "t_upper"], as_index=False
).agg(
    mean=("mean", "mean"),
    p10=("mean", lambda x: x.quantile(0.10)),
    p90=("mean", lambda x: x.quantile(0.90)),
)

plot_mean_with_percentile_band(
    death_summary,
    x_column="t_upper",
    y_label="Incident Deaths",
    x_label="Day",
    title="Incident Deaths",
)


# # # Attack rate: select the final value for each scenario, age group, and seed
# # attack_rate_pd = df_attack_rate.to_pandas()

# # final_attack_rate = attack_rate_pd.loc[
# #     attack_rate_pd["t_upper"].eq(
# #         attack_rate_pd.groupby(["scenario", "age_group", "seed"])[
# #             "t_upper"
# #         ].transform("max")
# #     )
# # ].reset_index(drop=True)
# # # Calculate statistics across seeds
# # attack_summary = (
# #     final_attack_rate.groupby(["scenario", "age_group"])["attack_rate"]
# #     .agg(
# #         mean="mean",
# #         p10=lambda x: x.quantile(0.10),
# #         p90=lambda x: x.quantile(0.90),
# #     )
# #     .reset_index()
# # )

# # age_groups = list(attack_summary["age_group"].unique())
# # scenario_order = scenarios

# # fig, ax = plt.subplots(figsize=(12, 7))

# # x = np.arange(len(age_groups))
# # bar_width = 0.8 / len(scenario_order)

# # for i, scenario in enumerate(scenario_order):
# #     plot_data = (
# #         attack_summary[attack_summary["scenario"] == scenario]
# #         .set_index("age_group")
# #         .reindex(age_groups)
# #     )

# #     positions = x + (i - (len(scenario_order) - 1) / 2) * bar_width

# #     # Asymmetric errors: mean-to-10th and mean-to-90th percentile
# #     error_bars = np.vstack(
# #         [
# #             plot_data["mean"] - plot_data["p10"],
# #             plot_data["p90"] - plot_data["mean"],
# #         ]
# #     )

# #     ax.bar(
# #         positions,
# #         plot_data["mean"],
# #         width=bar_width,
# #         yerr=error_bars,
# #         capsize=4,
# #         label=scenario.replace("\n", " "),
# #     )

# # ax.set_xticks(x)
# # ax.set_xticklabels(age_groups)
# # ax.set_xlabel("Age Group")
# # ax.set_ylabel("Final Attack Rate")
# # ax.set_title("Final Attack Rate by Age Group")
# # ax.legend(title="Scenario", bbox_to_anchor=(1.02, 1), loc="upper left")
# # ax.grid(axis="y", alpha=0.25)

# # plt.tight_layout()
# # plt.show()