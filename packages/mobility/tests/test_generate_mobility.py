from datetime import date, timedelta
from pathlib import Path
from unittest.mock import Mock

import polars as pl
import pytest
from mobility.generate_mobility import (
    COMMUNITY_COLUMNS,
    WORKPLACE_COLUMN,
    create_community_weights,
    establish_time_window,
    generate_community_mobility,
    generate_mobility_data,
    generate_workplace_mobility,
    get_normalized_proportional_reduction_from_relative_mobility,
    validate,
)
from polars.testing import assert_frame_equal

INPUT_PATH = Path("input")
MIN_DATE = date(2020, 1, 1)
MAX_DATE = date(2020, 1, 3)


@pytest.fixture
def community_weights():
    return create_community_weights(
        retail_and_recreation=0.34,
        grocery_and_pharmacy=0.33,
        parks=0.0,
        transit=0.33,
    )


@pytest.fixture
def mobility_frame():
    return pl.DataFrame(
        {
            "date": [MIN_DATE + timedelta(days=i) for i in range(3)],
            COMMUNITY_COLUMNS[0]: [-10.0, -20.0, 10.0],
            COMMUNITY_COLUMNS[1]: [-20.0, -40.0, 10.0],
            COMMUNITY_COLUMNS[2]: [900.0, -900.0, 900.0],
            COMMUNITY_COLUMNS[3]: [-30.0, -60.0, 10.0],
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
    actual = establish_time_window(
        source, min_date=MIN_DATE, max_date=MAX_DATE
    )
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
        actual = establish_time_window(
            source, min_date=MIN_DATE, max_date=MAX_DATE
        )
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
        establish_time_window(
            mobility_frame, min_date=min_date, max_date=max_date
        )


@pytest.mark.parametrize("values", [[-99.0, 0.0, 20.0], [10.0]])
def test_validate_data_accepts_values_greater_than_minus_100(values):
    source = pl.DataFrame({"value": values})
    validate(source, "value")


def test_establish_time_window_rejects_internal_gaps():
    source = pl.DataFrame(
        {"date": [date(2020, 1, 1), date(2020, 1, 3)], "value": [1.0, 3.0]}
    )
    with pytest.raises(ValueError, match="contains missing dates"):
        establish_time_window(source, date(2020, 1, 1), date(2020, 1, 3))


def test_establish_time_window_first_observation_after_year_pads_full_leap_year():
    source = pl.DataFrame({"date": [date(2021, 1, 5)], "value": [9.0]})
    actual = establish_time_window(
        source, min_date=date(2020, 1, 1), max_date=date(2020, 12, 31)
    )
    assert actual.height == 366
    assert actual["date"].to_list() == [
        date(2020, 1, 1) + timedelta(days=i) for i in range(366)
    ]
    assert actual["value"].to_list() == [0.0] * 366
    assert actual["t"].to_list() == list(range(366))


@pytest.mark.parametrize(
    ("values", "expected"),
    [
        (
            [-100, -50, -49.5, -24.75, 0, 10],
            [
                1.0,
                0.5454545454545454,
                0.5409090909090909,
                0.3159090909090909,
                0.0909090909090909,
                0.0,
            ],
        ),
        (
            [-20, -10, 0, 10],
            [1.0, 0.6666666666666667, 0.3333333333333335, 0.0],
        ),
        ([0, 5, 100], [1.0, 0.95, 0.0]),
    ],
)
def test_get_normalized_proportional_reduction_from_relative_mobility(
    values, expected
):
    source = pl.DataFrame(
        {
            "value": pl.Series(values, dtype=pl.Float64),
            "other": list(range(len(values))),
        }
    )
    actual = get_normalized_proportional_reduction_from_relative_mobility(
        source, "value"
    )
    assert actual[
        "normalized_proportional_reduction_value"
    ].to_list() == pytest.approx(expected, nan_ok=True)
    assert actual.schema["value"] == pl.Float64
    assert actual.schema["scalar_coefficient"] == pl.Float64
    assert actual.schema["proportional_value"] == pl.Float64
    assert actual.schema["proportional_reduction_value"] == pl.Float64
    assert (
        actual.schema["normalized_proportional_reduction_value"] == pl.Float64
    )
    assert actual["other"].to_list() == source["other"].to_list()
    assert source["value"].to_list() == values


@pytest.mark.parametrize(
    ("values", "message"),
    [
        (
            [-200, -100, -99, -49.5, 0, 20],
            "Column 'value' values must be greater than -100.",
        ),
        (
            [-10, None, -5],
            "Column 'value' must not contain nulls.",
        ),
        (
            [None, None],
            "Column 'value' must not contain nulls.",
        ),
    ],
)
def test_normalized_reduction_rejects_invalid_values(values, message):
    source = pl.DataFrame(
        {
            "value": pl.Series(values, dtype=pl.Float64),
            "other": list(range(len(values))),
        }
    )

    with pytest.raises(ValueError) as exc_info:
        get_normalized_proportional_reduction_from_relative_mobility(
            source, "value"
        )

    assert str(exc_info.value) == message


def test_generate_community_mobility_uses_weights_and_ignores_nonzero_parks(
    mobility_frame, community_weights
):
    actual = generate_community_mobility(
        mobility_frame,
        community_weights,
        MIN_DATE,
        MAX_DATE,
    )

    column = "normalized_proportional_reduction_community_mobility"
    assert actual.columns == ["date", column]

    # Weighted values: -19.9, -39.8, 10.
    # Normalized reduction = (maximum - value) / (maximum - minimum).
    assert actual[column].to_list() == pytest.approx([29.9 / 49.8, 1.0, 0.0])
    assert actual["date"].to_list() == mobility_frame["date"].to_list()


def test_generate_workplace_mobility_normalizes_relative_to_maximum(
    mobility_frame,
):
    actual = generate_workplace_mobility(
        mobility_frame,
        MIN_DATE,
        MAX_DATE,
    )

    column = "normalized_proportional_reduction_workplace_mobility"
    assert actual.columns == ["date", column]

    # Values: -25, -99, 20; range: 119.
    assert actual[column].to_list() == pytest.approx([45 / 119, 1.0, 0.0])
    assert actual["date"].to_list() == mobility_frame["date"].to_list()


@pytest.mark.parametrize(
    ("generator", "column"),
    [
        (
            generate_community_mobility,
            "normalized_proportional_reduction_community_mobility",
        ),
        (
            generate_workplace_mobility,
            "normalized_proportional_reduction_workplace_mobility",
        ),
    ],
)
def test_generators_apply_padding_and_exclude_out_of_window_extremes(
    generator, column, community_weights
):
    source = pl.DataFrame(
        {
            "date": [MAX_DATE, date(2021, 1, 1)],
            **{
                name: [-10.0, -99.0]
                for name in COMMUNITY_COLUMNS + [WORKPLACE_COLUMN]
            },
        }
    )

    kwargs = {"min_date": MIN_DATE, "max_date": MAX_DATE}
    if generator is generate_community_mobility:
        kwargs["community_weights"] = community_weights

    with pytest.warns(UserWarning, match="baseline period.*imputed"):
        actual = generator(source, **kwargs)

    assert actual.columns == ["date", column]
    assert actual["date"].to_list() == [
        MIN_DATE + timedelta(days=i) for i in range(3)
    ]
    assert actual[column].to_list() == pytest.approx([0.0, 0.0, 1.0])


def test_generate_mobility_data_load_failure_creates_no_outputs(
    tmp_path, monkeypatch
):
    directory = tmp_path / "input"
    loader = Mock(side_effect=RuntimeError("unavailable"))
    monkeypatch.setattr("mobility.generate_mobility.load_state", loader)

    with pytest.raises(RuntimeError, match="unavailable"):
        generate_mobility_data(
            state="Indiana",
            output=directory,
            cache=True,
            plot=False,
            min_date=MIN_DATE,
            max_date=MAX_DATE,
            retail_and_recreation=0.34,
            grocery_and_pharmacy=0.33,
            parks=0.0,
            transit=0.33,
        )

    loader.assert_called_once_with("Indiana", True, directory)
    assert not directory.exists()
