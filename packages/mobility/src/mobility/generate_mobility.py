import argparse
import warnings
from datetime import date, timedelta
from pathlib import Path

import matplotlib.pyplot as plt
import polars as pl

from mobility.load_mobility import load_state

COMMUNITY_COLUMNS = [
    "retail_and_recreation_percent_change_from_baseline",
    "grocery_and_pharmacy_percent_change_from_baseline",
    "parks_percent_change_from_baseline",
    "transit_stations_percent_change_from_baseline",
]

WORKPLACE_COLUMN = "workplaces_percent_change_from_baseline"


def establish_time_window(
    df: pl.DataFrame, min_date: pl.Date, max_date: pl.Date
) -> pl.DataFrame:
    first_date = df.get_column("date").min()
    last_date = df.get_column("date").max()
    if max_date > last_date:
        raise ValueError(
            "The requested mobility data is outside the scope of Google mobility data."
        )
    if min_date < date(2020, 1, 1):
        raise ValueError(
            "The requested mobility data is outside the scope of Google mobility data. "
        )
    window = df.filter(
        pl.col("date").is_between(
            pl.lit(min_date),
            pl.lit(max_date),
            closed="both",
        )
    )
    if window.height == (max_date - min_date).days + 1:
        result = window.sort("date").with_row_index("t", offset=0)
    else:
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
        result = (
            pl.concat([padding, window])
            .sort("date")
            .with_row_index("t", offset=0)
        )

    date_column = result.get_column("date")
    if date_column.null_count() > 0:
        raise ValueError("Column 'date' must not contain nulls.")

    expected_dates = pl.date_range(
        min_date, max_date, interval="1d", eager=True
    )
    missing_dates = expected_dates.filter(~expected_dates.is_in(date_column))
    if missing_dates.len() > 0:
        raise ValueError("Column 'date' contains missing dates.")

    return result


def validate(df: pl.DataFrame, column: str):
    if df.get_column(column).null_count() > 0:
        raise ValueError(f"Column '{column}' must not contain nulls.")
    if not (df.get_column(column) > -100).all():
        raise ValueError(
            f"Column '{column}' values must be greater than -100."
        )


def get_normalized_proportional_reduction_from_relative_mobility(
    df: pl.DataFrame, column: str
) -> pl.DataFrame:
    return (
        # Convert percentage changes into scalar multipliers relative to baseline.
        df.with_columns(
            (1.0 + pl.col(column) / 100).alias("scalar_coefficient")
        )
        # Scale multipliers relative to the maximum observed mobility.
        .with_columns(
            (
                pl.col("scalar_coefficient") / pl.max("scalar_coefficient")
            ).alias("proportional_" + column)
        )
        # Express mobility as a reduction from the observed maximum.
        .with_columns(
            (1 - pl.col("proportional_" + column)).alias(
                "proportional_reduction_" + column
            )
        )
        # Normalize reductions by the largest reduction (if nonzero).
        .with_columns(
            (
                pl.col("proportional_reduction_" + column)
                / pl.max("proportional_reduction_" + column)
            ).alias("normalized_proportional_reduction_" + column)
        )
    )


def generate_community_mobility(
    df: pl.DataFrame, community_weights: dict, min_date: date, max_date: date
) -> pl.DataFrame:
    df = df.with_columns(
        sum(
            pl.col(column) * weight
            for column, weight in community_weights.items()
        ).alias("community_mobility")
    ).select("date", "community_mobility")
    df = establish_time_window(df, min_date, max_date)
    validate(df, "community_mobility")
    df = get_normalized_proportional_reduction_from_relative_mobility(
        df, "community_mobility"
    )
    print(df)
    df = df.drop(
        [
            "scalar_coefficient",
            "t",
            "community_mobility",
            "proportional_community_mobility",
            "proportional_reduction_community_mobility",
        ]
    )
    return df


def generate_workplace_mobility(
    df: pl.DataFrame, min_date: date, max_date: date
) -> pl.DataFrame:
    df = df.with_columns(
        pl.col(WORKPLACE_COLUMN).alias("workplace_mobility")
    ).select("date", "workplace_mobility")
    df = establish_time_window(df, min_date, max_date)
    validate(df, "workplace_mobility")
    df = get_normalized_proportional_reduction_from_relative_mobility(
        df, "workplace_mobility"
    )
    df = df.drop(
        [
            "scalar_coefficient",
            "t",
            "workplace_mobility",
            "proportional_workplace_mobility",
            "proportional_reduction_workplace_mobility",
        ]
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


def create_community_weights(
    retail_and_recreation: float, 
    grocery_and_pharmacy: float, 
    parks: float, 
    transit: float
) -> dict:
    weights = dict(zip(COMMUNITY_COLUMNS, [retail_and_recreation, grocery_and_pharmacy, parks, transit]))

    if any(weight < 0 for weight in weights.values()):
        raise ValueError("Community weights must be non-negative.")

    total_weight = sum(weights.values())
    if abs(total_weight - 1.0) > 1e-9:
        raise ValueError("Community weights must sum to 1.")

    return weights


def generate_mobility_data(
    state: str,
    output: Path,
    cache: bool,
    plot: bool,
    min_date: date,
    max_date: date,
    retail_and_recreation: float,
    grocery_and_pharmacy: float,
    parks: float,
    transit: float,
) -> pl.DataFrame:
    community_weights = create_community_weights(
        retail_and_recreation, grocery_and_pharmacy, parks, transit
    )
    df = load_state(state, cache, output)
    community_df = generate_community_mobility(
        df, community_weights, min_date, max_date
    )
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
        help="Output directory for the mobility data (default: input).",
    )
    parser.add_argument(
        "--cache",
        default=True,
        help="Use cached mobility data if available (default: True).",
    )
    parser.add_argument(
        "--plot",
        default=False,
        help="Plot mobility data after generation (default: False).",
    )
    parser.add_argument(
        "--min-date",
        type=date.fromisoformat,
        default=date(2020, 1, 1),
        help="Minimum date for mobility data (default: 2020-01-01).",
    )
    parser.add_argument(
        "--max-date",
        type=date.fromisoformat,
        default=date(2020, 12, 31),
        help="Maximum date for mobility data (default: 2020-12-31).",
    )
    parser.add_argument(
        "--retail",
        default=0.34,
        help="Retail and recreation mobility weight (default: 0.34).",
    )
    parser.add_argument(
        "--grocery",
        default=0.33,
        help="Grocery and pharmacy mobility weight (default: 0.33).",
    )
    parser.add_argument(
        "--parks", default=0.0, help="Parks mobility weight (default: 0.1)."
    )
    parser.add_argument(
        "--transit",
        default=0.33,
        help="Transit stations mobility weight (default: 0.23).",
    )
    args = parser.parse_args()
    generate_mobility_data(
        args.state,
        args.output,
        args.cache,
        args.plot,
        args.min_date,
        args.max_date,
        args.retail,
        args.grocery,
        args.parks,
        args.transit,
    )
