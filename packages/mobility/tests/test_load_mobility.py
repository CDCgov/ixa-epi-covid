from datetime import date
from io import BytesIO
from unittest.mock import Mock

import polars as pl
import pytest
from mobility.load_mobility import (
    cast_mobility_columns,
    filename_date,
    filter_files,
    load_state,
    read_state,
)
from polars.testing import assert_frame_equal

API_URL = (
    "https://api.github.com/repos/midas-network/COVID-19/contents/"
    "data/mobility/global/google_mobility"
)


MOBILITY_COLUMNS = [
    "retail_and_recreation_percent_change_from_baseline",
    "grocery_and_pharmacy_percent_change_from_baseline",
    "parks_percent_change_from_baseline",
    "transit_stations_percent_change_from_baseline",
    "workplaces_percent_change_from_baseline",
    "residential_percent_change_from_baseline",
]


def csv_bytes(state="Indiana", day="2020-02-15", **extra):
    data = {
        "sub_region_1": [state],
        "sub_region_2": [None],
        "date": [day],
        **{column: ["-12.5"] for column in MOBILITY_COLUMNS},
        **extra,
    }
    return pl.DataFrame(data).write_csv().encode()


def file_item(name):
    return {
        "type": "file",
        "name": name,
        "path": f"data/{name}",
        "download_url": f"https://example.test/{name}",
    }


def response(*, items=None, content=b""):
    result = Mock()
    result.json.return_value = items
    result.content = content
    return result


@pytest.mark.parametrize(
    ("name", "expected"),
    [
        ("mobility_20200229.csv", date(2020, 2, 29)),
        ("mobility_2020-02-29.csv.zip", date(2020, 2, 29)),
        ("MOBILITY_20201231.CSV.ZIP", date(2020, 12, 31)),
        ("2020-01-01.csv", date(2020, 1, 1)),
        ("mobility_20210229.csv", None),
        ("mobility_2020-13-01.csv", None),
        ("mobility.csv", None),
        ("mobility_latest.csv.zip", None),
    ],
)
def test_filename_date(name, expected):
    assert filename_date({"name": name}) == expected


def test_filter_files_accepts_iterators_and_preserves_order():
    first = file_item("mobility_20200102.csv")
    second = file_item("mobility_2020-01-01.csv.zip")
    files = iter([first, file_item("README.csv"), second])
    assert filter_files(files) == [first, second]


def test_filter_files_empty():
    assert filter_files([]) == []


def test_read_state_selects_state_totals_and_preserves_strings():
    source = BytesIO(
        b"sub_region_1,sub_region_2,date,identifier,value\n"
        b"Indiana,,2020-02-15,001,-10\n"
        b"Indiana,Marion County,2020-02-15,002,mixed\n"
        b"Ohio,,2020-02-15,003,5\n"
        b",,2020-02-15,004,0\n"
    )
    actual = read_state(source, "Indiana")
    expected = pl.DataFrame(
        {
            "sub_region_1": ["Indiana"],
            "sub_region_2": [None],
            "date": ["2020-02-15"],
            "identifier": ["001"],
            "value": ["-10"],
        },
        schema_overrides={"sub_region_2": pl.String},
    )
    assert_frame_equal(actual, expected)


def test_cast_mobility_columns_converts_types_and_preserves_nulls():
    source = pl.DataFrame(
        {
            "date": ["2020-02-15", "2020-02-16"],
            "identifier": ["001", "002"],
            **{column: ["-12.5", None] for column in MOBILITY_COLUMNS},
        }
    )
    expected = pl.DataFrame(
        {
            "date": [date(2020, 2, 15), date(2020, 2, 16)],
            "identifier": ["001", "002"],
            **{column: [-12.5, None] for column in MOBILITY_COLUMNS},
        }
    )
    assert_frame_equal(cast_mobility_columns(source), expected)


def test_load_state_selects_latest_dated_file_and_defaults_to_indiana(
    monkeypatch,
):
    old = file_item("mobility_2020-01-01.csv")
    latest = file_item("mobility_20200215.csv")
    listing = Mock(return_value=iter([latest, file_item("latest.csv"), old]))
    monkeypatch.setattr("mobility.load_mobility.list_files", listing)
    download = response(content=csv_bytes())
    get = Mock(return_value=download)
    monkeypatch.setattr("mobility.load_mobility.session.get", get)

    actual = load_state()

    listing.assert_called_once_with(API_URL)
    get.assert_called_once_with(latest["download_url"], timeout=(30, 300))
    download.raise_for_status.assert_called_once_with()
    assert actual["sub_region_1"].to_list() == ["Indiana"]
    assert actual["date"].to_list() == [date(2020, 2, 15)]
    for column in MOBILITY_COLUMNS:
        assert actual.schema[column] == pl.Float64
        assert actual[column].to_list() == [-12.5]
