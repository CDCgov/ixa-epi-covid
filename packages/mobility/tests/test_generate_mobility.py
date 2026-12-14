from datetime import date, timedelta
from pathlib import Path
from unittest.mock import Mock

import polars as pl
import pytest
from mobility.generate_mobility import (
    bound_and_convert_mobility,
    establish_time_window,
    generate_community_mobility,
    generate_mobility_data,
    generate_workplace_mobility,
    validate
)
from polars.testing import assert_frame_equal

COMMUNITY_COLUMNS = [
    "retail_and_recreation_percent_change_from_baseline",
    "grocery_and_pharmacy_percent_change_from_baseline",
    "parks_percent_change_from_baseline",
    "transit_stations_percent_change_from_baseline",
]

WORKPLACE_COLUMN = "workplaces_percent_change_from_baseline"

INPUT_PATH = Path("input")
MIN_DATE = date(2020, 1, 1)
MAX_DATE = date(2020, 1, 3)


@pytest.fixture
def community_weights():
    return dict(zip(COMMUNITY_COLUMNS, [0.34, 0.33, 0.0, 0.33]))


@pytest.fixture
def mobility_frame():
    return pl.DataFrame(
        {
            "date": [MIN_DATE + timedelta(days=i) for i in range(3)],
            COMMUNITY_COLUMNS[0]: [-10.0, -20.0, 10.0],
            COMMUNITY_COLUMNS[1]: [-20.0, -40.0, 10.0],
            COMMUNITY_COLUMNS[2]: [900.0, -900.0, 900.0],
            COMMUNITY_COLUMNS[3]: [-30.0, -60.0, 10.0],
            # -100 is now invalid; use -99 for the valid-data fixture.
            WORKPLACE_COLUMN: [-25.0, -99.0, 20.0],
        }
    )


def test_establish_time_window_filters_inclusively_sorts_and_indexes():
    source = pl.DataFrame(
        {
            "date": [date(2020, 1, day) for day in (4, 3, 1, 2)],
            "value": [4.0, 3.0, 1.0, 2.0],
        }
    )
    actual = establish_time_window(source, MIN_DATE, MAX_DATE)
    expected = pl.DataFrame(
        {
            "t": pl.Series([0, 1, 2], dtype=pl.UInt32),
            "date": [date(2020, 1, day) for day in (1, 2, 3)],
            "value": [1.0, 2.0, 3.0],
        }
    )
    assert_frame_equal(actual, expected)


def test_establish_time_window_pads_leading_days_and_preserves_column_types():
    source = pl.DataFrame(
        {
            "value": pl.Series([3], dtype=pl.Int64),
            "date": [MAX_DATE],
            "label": ["observed"],
            "flag": [True],
            "fraction": [2.5],
        }
    )
    with pytest.warns(UserWarning, match="baseline period.*imputed"):
        actual = establish_time_window(source, MIN_DATE, MAX_DATE)
    expected = pl.DataFrame(
        {
            "t": pl.Series([0, 1, 2], dtype=pl.UInt32),
            "value": pl.Series([0, 0, 3], dtype=pl.Int64),
            "date": [date(2020, 1, day) for day in (1, 2, 3)],
            "label": [None, None, "observed"],
            "flag": [None, None, True],
            "fraction": [0.0, 0.0, 2.5],
        }
    )
    assert_frame_equal(actual, expected)

@pytest.mark.parametrize(
    ("min_date", "max_date"),
    [
        (date(2019, 12, 31), MAX_DATE),
        (MIN_DATE, date(2020, 1, 4)),
    ],
)
def test_establish_time_window_rejects_dates_outside_supported_scope(
    mobility_frame, min_date, max_date
):
    with pytest.raises(ValueError, match="outside the scope"):
        establish_time_window(mobility_frame, min_date, max_date)


@pytest.mark.parametrize("values", [[-99.0, 0.0, 20.0], [10.0]])
def test_validate_data_accepts_values_greater_than_minus_100(values):
    source = pl.DataFrame({"value": values})
    validate(source, "value")


@pytest.mark.parametrize(
    ("values", "message"),
    [
        ([-10.0, None], "must not contain nulls"),
        ([None, None], "must not contain nulls"),
        ([-100.0, 0.0], "must be greater than -100"),
        ([-101.0, 0.0], "must be greater than -100"),
    ],
)

def test_validate_data_rejects_invalid_values(values, message):
    source = pl.DataFrame({"value": pl.Series(values, dtype=pl.Float64)})
    with pytest.raises(ValueError, match=message):
        validate(source, "value")

def test_establish_time_window_does_not_fill_internal_or_trailing_gaps():
    source = pl.DataFrame(
        {"date": [date(2020, 1, 1), date(2020, 1, 3)], "value": [1.0, 3.0]}
    )
    actual = establish_time_window(source)
    assert actual["date"].to_list() == source["date"].to_list()
    assert actual["t"].to_list() == [0, 1]


def test_establish_time_window_first_observation_after_year_pads_full_leap_year():
    source = pl.DataFrame({"date": [date(2021, 1, 5)], "value": [9.0]})
    actual = establish_time_window(source)
    assert actual.height == 366
    assert actual["date"].to_list() == [
        date(2020, 1, 1) + timedelta(days=i) for i in range(366)
    ]
    assert actual["value"].to_list() == [0.0] * 366
    assert actual["t"].to_list() == list(range(366))


def test_establish_time_window_empty_input_preserves_typed_schema():
    source = pl.DataFrame(schema={"date": pl.Date, "value": pl.Float64})
    actual = establish_time_window(source)
    assert actual.is_empty()
    assert actual.schema == {
        "t": pl.UInt32,
        "date": pl.Date,
        "value": pl.Float64,
    }


@pytest.mark.parametrize(
    ("values", "expected"),
    [
        ([-200, -100, -99, -49.5, 0, 20], [-1.0, -1.0, -1.0, -0.5, 0.0, 0.0]),
        ([-20, -10, 0, 10], [-1.0, -0.5, 0.0, 0.0]),
        ([0, 5, 100], [0.0, 0.0, 0.0]),
        ([-10, None, -5], [-1.0, None, -0.5]),
        ([None, None], [None, None]),
        ([], []),
    ],
)
def test_bound_and_convert_mobility(values, expected):
    source = pl.DataFrame(
        {
            "value": pl.Series(values, dtype=pl.Float64),
            "other": list(range(len(values))),
        }
    )
    actual = bound_and_convert_mobility(source, "value")
    assert actual["value"].to_list() == pytest.approx(expected, nan_ok=True)
    assert actual.schema["value"] == pl.Float64
    assert actual["other"].to_list() == source["other"].to_list()
    assert source["value"].to_list() == values


def test_generate_community_mobility_uses_weights_and_ignores_nonzero_parks(
    mobility_frame,
):
    actual = generate_community_mobility(mobility_frame)
    # Weighted values are -19.9, -39.8, and +10 before normalization.
    assert actual.columns == ["t", "date", "community_mobility"]
    assert actual["community_mobility"].to_list() == pytest.approx(
        [-0.5, -1.0, 0.0]
    )
    assert actual["date"].to_list() == mobility_frame["date"].to_list()
    assert actual["t"].to_list() == [0, 1, 2]


def test_generate_workplace_mobility_bounds_before_normalizing(mobility_frame):
    actual = generate_workplace_mobility(mobility_frame)
    assert actual.columns == ["t", "date", "workplace_mobility"]
    assert actual["workplace_mobility"].to_list() == pytest.approx(
        [-25 / 99, -1.0, 0.0]
    )
    assert actual["date"].to_list() == mobility_frame["date"].to_list()
    assert actual["t"].to_list() == [0, 1, 2]


@pytest.mark.parametrize(
    ("generator", "column"),
    [
        (generate_community_mobility, "community_mobility"),
        (generate_workplace_mobility, "workplace_mobility"),
    ],
)
def test_generators_apply_padding_and_exclude_out_of_window_extremes(
    generator, column
):
    source = pl.DataFrame(
        {
            "date": [date(2020, 1, 3), date(2021, 1, 1)],
            **{
                name: [-10.0, -99.0]
                for name in [*COMMUNITY_WEIGHTS, WORKPLACE_COLUMN]
            },
        }
    )
    actual = generator(source)
    assert actual["date"].to_list() == [
        date(2020, 1, day) for day in (1, 2, 3)
    ]
    assert actual["t"].to_list() == [0, 1, 2]
    assert actual[column].to_list() == pytest.approx([0.0, 0.0, -1.0])


def test_generate_mobility_data_load_failure_creates_no_outputs(
    tmp_path, monkeypatch
):
    directory = tmp_path / "input"
    monkeypatch.setattr("mobility.generate_mobility.INPUT_PATH", directory)
    monkeypatch.setattr(
        "mobility.generate_mobility.load_state",
        Mock(side_effect=RuntimeError("unavailable")),
    )
    with pytest.raises(RuntimeError, match="unavailable"):
        generate_mobility_data("Indiana")
    assert not directory.exists()
