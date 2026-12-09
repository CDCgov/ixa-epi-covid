import argparse
from datetime import date, timedelta
import json
from pathlib import Path
import warnings

import matplotlib.pyplot as plt
import polars as pl

from mobility.load_mobility import load_state

COMMUNITY_WEIGHTS = {
    "retail_and_recreation_percent_change_from_baseline": 0.34,
    "grocery_and_pharmacy_percent_change_from_baseline": 0.33,
    "parks_percent_change_from_baseline": 0,
    "transit_stations_percent_change_from_baseline": 0.33,
}

WORKPLACE_COLUMN = "workplaces_percent_change_from_baseline"


def establish_time_window(df: pl.DataFrame, min_date: pl.Date, max_date: pl.Date) -> pl.DataFrame:
    first_date = df.get_column("date").min()
    last_date = df.get_column("date").max()
    if max_date > last_date:
        raise ValueError(
            "The requested mobility data is outside the scope of Google mobility data."
        )
    if min_date < pl.Date("2020-01-01"):
        raise ValueError(
            "The requested mobility data is outside the scope of Google mobility data. "
        )
    window = df.filter(
        pl.col("date")
        .is_between(
            pl.lit(min_date),
            pl.lit(max_date),
            closed="both",
        )
    )
    if window.height == int(max_date - min_date) + 1:
        return window.sort("date").with_row_index("t", offset=0)

    warnings.warn(
        "The baseline period of Google mobility will be imputed and added to the mobility data.",
        stacklevel=2,
    )

    padding = pl.DataFrame(
        {
            "date": pl.date_range(
                min_date,
                min(first_date - timedelta(days=1), max_date),
                interval="1d",
                eager=True,
            )
        }
    ).select(
        pl.col("date")
        if column == "date"
        else pl.lit(0.0 if dtype.is_numeric() else None)
        .cast(dtype)
        .alias(column)
        for column, dtype in df.schema.items()
    )
    return (
        pl.concat([padding, window]).sort("date").with_row_index("t", offset=0)
    )

def validate_data(df: pl.DataFrame, column: str):
    if df.get_column(column).null_count() > 0:
        raise ValueError(f"Column '{column}' must not contain nulls.")
    if not df.get_column(column).is_between(-100, 0, closed="both").all():
        raise ValueError(f"Column '{column}' values must be between -100 and 0 inclusive.")

def bound_and_convert_mobility(df: pl.DataFrame, column: str) -> pl.DataFrame:
    mobility = (
        pl.when(pl.col(column) > 0)
        .then(0)
        .otherwise(pl.col(column))
        .cast(pl.Float64)
    )
    return df.with_columns(
        pl.when(mobility.min() < 0)
        .then(-1 * mobility / mobility.min())
        .otherwise(mobility)
        .alias(column)
    )


def generate_community_mobility(df: pl.DataFrame, community_weights: dict = COMMUNITY_WEIGHTS, min_date: pl.Date = None, max_date: pl.Date = None) -> pl.DataFrame:
    df = df.with_columns(
        sum(
            pl.col(column) * weight
            for column, weight in community_weights.items()
        ).alias("community_mobility")
    ).select("date", "community_mobility")
    df = establish_time_window(df, min_date, max_date)
    validate_data(df, "community_mobility")
    df = bound_and_convert_mobility(df, "community_mobility")
    # Multiple the mobility by negative one to invert the values for ixa-epi-covid
    # itinerary modifiers 
    df = df.with_columns(
        (-1 * pl.col("community_mobility")).alias("community_mobility")
    )
    return df


def generate_workplace_mobility(df: pl.DataFrame, min_date: pl.Date = None, max_date: pl.Date = None) -> pl.DataFrame:
    df = df.with_columns(
        pl.col(WORKPLACE_COLUMN).alias("workplace_mobility")
    ).select("date", "workplace_mobility")
    df = establish_time_window(df, min_date, max_date)
    validate_data(df, "workplace_mobility")
    df = bound_and_convert_mobility(df, "workplace_mobility")
    # Multiple the mobility by negative one to invert the values for ixa-epi-covid
    # itinerary modifiers 
    df = df.with_columns(
        (-1 * pl.col("workplace_mobility")).alias("workplace_mobility")
    )
    return df


def plot_mobility(df: pl.DataFrame, column: str):
    plt.figure(figsize=(10, 6))
    plt.plot(df["date"], df[column], label=column)
    plt.xlabel("Date")
    plt.ylabel("Mobility")
    plt.title(f"{column} over time")
    plt.legend()
    plt.show()


def generate_mobility_data(state: str, output: Path, cache: bool, plot: bool, min_date: pl.Date, max_date: pl.Date) -> pl.DataFrame:
    df = load_state(state, cache, output)
    community_weights = json.loads(args.community_weights) if args.community_weights else {}
    community_df = generate_community_mobility(df, community_weights, min_date, max_date)
    workplace_df = generate_workplace_mobility(df, min_date, max_date)
    
    community_df.write_csv(output / f"{state}_community_mobility.csv")
    workplace_df.write_csv(output / f"{state}_workplace_mobility.csv")
    if plot:
        plot_mobility(community_df, "community_mobility")
        plot_mobility(workplace_df, "workplace_mobility")



if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description="Generate mobility data for a state."
    )
    parser.add_argument(
        "--state",
        default="Indiana",
        help="State name (default: Indiana; quote names containing spaces).",
    )
    parser.add_argument(
        "-o",
        "--output",
        default=Path("input"),
        help="Output directory for the mobility data (default: input)."
    )
    parser.add_argument(
        "--cache",
        default=True,
        help="Use cached mobility data if available (default: True)."
    )
    parser.add_argument(
        "--plot",
        default=False,
        help="Plot mobility data after generation (default: False)."
    )
    parser.add_argument(
        "--min-date",
        default=pl.Date("2020-01-01"),
        help="Minimum date for mobility data (default: 2020-01-01)."
    )
    parser.add_argument(
        "--max-date",
        default=pl.Date("2020-12-31"),
        help="Maximum date for mobility data (default: 2020-12-31)."
    )
    parser.add_argument(
        "--community-weights",
        default=None,
        help="JSON string specifying community mobility weights (default: None)."
    )
    args = parser.parse_args()
    generate_mobility_data(args.state, args.output, args.cache, args.plot, args.min_date, args.max_date)
