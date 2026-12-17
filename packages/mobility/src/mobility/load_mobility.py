from datetime import datetime
from io import BytesIO
from pathlib import Path
from zipfile import ZipFile

import polars as pl
import requests

API_URL = (
    "https://api.github.com/repos/midas-network/COVID-19/contents/"
    "data/mobility/global/google_mobility"
)

session = requests.Session()
session.headers["User-Agent"] = "indiana-mobility-loader"


def filename_date(item):
    name = item["name"].lower().removesuffix(".zip").removesuffix(".csv")
    date_text = name.rsplit("_", 1)[-1]

    for date_format in ("%Y%m%d", "%Y-%m-%d"):
        try:
            return datetime.strptime(date_text, date_format).date()
        except ValueError:
            pass


def list_files(url):
    """Find CSV and CSV.ZIP files, including any subdirectories."""
    response = session.get(url, params={"ref": "master"}, timeout=60)
    response.raise_for_status()

    for item in response.json():
        if item["type"] == "dir":
            yield from list_files(item["url"])
        elif item["name"].lower().endswith((".csv", ".csv.zip")):
            yield item


def filter_files(files):
    return [f for f in files if filename_date(f) is not None]


def cast_mobility_columns(df: pl.DataFrame) -> pl.DataFrame:
    """Convert the date and mobility measurements to Date and Float64."""
    float_columns = [
        "retail_and_recreation_percent_change_from_baseline",
        "grocery_and_pharmacy_percent_change_from_baseline",
        "parks_percent_change_from_baseline",
        "transit_stations_percent_change_from_baseline",
        "workplaces_percent_change_from_baseline",
        "residential_percent_change_from_baseline",
    ]
    return df.with_columns(
        pl.col("date").str.to_date(format="%Y-%m-%d"),
        pl.col(float_columns).cast(pl.Float64),
    )


def load_state(
    state: str = "Indiana",
    cache: bool = True,
    cache_path: Path = Path("input"),
):
    cache_file = cache_path / "google_mobility.csv"
    if cache and cache_file.is_file():
        df = pl.read_csv(cache_file)
    else:
        files = filter_files(list_files(API_URL))
        if not files:
            raise ValueError("No CSV or CSV.ZIP files found.")

        latest = max(files, key=filename_date)
        name = latest["path"]
        print(f"Reading latest file: {name}", flush=True)

        response = session.get(latest["download_url"], timeout=(30, 300))
        response.raise_for_status()

        frames = {}

        if name.lower().endswith(".zip"):
            with ZipFile(BytesIO(response.content)) as archive:
                for member in archive.infolist():
                    if (
                        not member.is_dir()
                        and member.filename.lower().endswith(".csv")
                    ):
                        key = f"{name}!{member.filename}"
                        with archive.open(member) as csv_file:
                            frames[key] = pl.read_csv(
                                csv_file, infer_schema=False
                            )
        else:
            frames[name] = pl.read_csv(
                BytesIO(response.content), infer_schema=False
            )

        # Combine the filtered results, accommodating different columns.
        df = (
            pl.concat(list(frames.values()), how="diagonal_relaxed")
            if frames
            else pl.DataFrame()
        )
        if cache:
            cache_path.mkdir(parents=True, exist_ok=True)
            df.write_csv(cache_file)

    df = df.filter(
        (pl.col("sub_region_1") == state) & pl.col("sub_region_2").is_null()
    )
    return cast_mobility_columns(df)
