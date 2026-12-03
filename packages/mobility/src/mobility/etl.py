from io import BytesIO
from zipfile import ZipFile

import polars as pl
import requests
from datetime import datetime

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

def read_state(source, state: str):
    # Read as strings to preserve identifiers and avoid mixed-type errors.
    df = pl.read_csv(source, infer_schema=False)
    return df.filter(pl.col("sub_region_1") == state)

def load_state(state: str = "Indiana"):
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
                if not member.is_dir() and member.filename.lower().endswith(".csv"):
                    key = f"{name}!{member.filename}"
                    with archive.open(member) as csv_file:
                        frames[key] = read_state(csv_file, state)
    else:
        frames[name] = read_state(BytesIO(response.content), state)

    # Combine the filtered results, accommodating different columns.
    return pl.concat(list(frames.values()), how="diagonal_relaxed") if frames else pl.DataFrame()
