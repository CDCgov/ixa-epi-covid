import argparse
from datetime import date, timedelta
from pathlib import Path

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

INPUT_PATH = Path("input")
DEFAULT_STATE = "Indiana"
MIN_DATE = "2020-01-01"
MAX_DATE = "2020-12-31"


def establish_time_window(df: pl.DataFrame) -> pl.DataFrame:
    df = df.with_columns(pl.col("date").cast(pl.Date))
    first_date = df.get_column("date").min()
    min_date = date.fromisoformat(MIN_DATE)
    max_date = date.fromisoformat(MAX_DATE)
    window = df.filter(
        pl.col("date")
        .cast(pl.Date)
        .is_between(
            pl.lit(MIN_DATE).cast(pl.Date),
            pl.lit(MAX_DATE).cast(pl.Date),
            closed="both",
        )
    )
    if first_date is None or first_date <= min_date:
        return window.sort("date").with_row_index("t", offset=0)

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


def bound_and_convert_mobility(df: pl.DataFrame, column: str) -> pl.DataFrame:
    mobility = (
        pl.when(pl.col(column) <= -100)
        .then(-99)
        .when(pl.col(column) > 0)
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


def generate_community_mobility(df: pl.DataFrame) -> pl.DataFrame:
    df = df.with_columns(
        sum(
            pl.col(column) * weight
            for column, weight in COMMUNITY_WEIGHTS.items()
        ).alias("community_mobility")
    ).select("date", "community_mobility")
    df = establish_time_window(df)
    df = bound_and_convert_mobility(df, "community_mobility")
    return df


def generate_workplace_mobility(df: pl.DataFrame) -> pl.DataFrame:
    df = df.with_columns(
        pl.col(WORKPLACE_COLUMN).alias("workplace_mobility")
    ).select("date", "workplace_mobility")
    df = establish_time_window(df)
    df = bound_and_convert_mobility(df, "workplace_mobility")
    return df


def plot_mobility(df: pl.DataFrame, column: str):
    plt.figure(figsize=(10, 6))
    plt.plot(df["date"], df[column], label=column)
    plt.xlabel("Date")
    plt.ylabel("Mobility")
    plt.title(f"{column} over time")
    plt.legend()
    plt.show()


def generate_mobility_data(state: str) -> pl.DataFrame:
    cache_path = INPUT_PATH / f"{state}_mobility.csv"
    if cache_path.is_file():
        df = pl.read_csv(cache_path, try_parse_dates=True)
    else:
        df = load_state(state)
        INPUT_PATH.mkdir(parents=True, exist_ok=True)
        df.write_csv(cache_path)
    community_df = generate_community_mobility(df)
    workplace_df = generate_workplace_mobility(df)
    plot_mobility(community_df, "community_mobility")
    plot_mobility(workplace_df, "workplace_mobility")
    community_df.write_csv(INPUT_PATH / f"{state}_community_mobility.csv")
    workplace_df.write_csv(INPUT_PATH / f"{state}_workplace_mobility.csv")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description="Generate mobility data for a state."
    )
    parser.add_argument(
        "-s",
        "--state",
        default=DEFAULT_STATE,
        help="State name (default: Indiana; quote names containing spaces).",
    )
    args = parser.parse_args()
    generate_mobility_data(args.state)
