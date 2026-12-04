from io import BytesIO
from unittest.mock import ANY, patch

import polars as pl
import pytest
from mobility.etl import (
    get_linelist_data,
    get_perkins_et_al_posteriors,
    read_bytes,
)

API_URL = (
    "https://api.github.com/repos/midas-network/COVID-19/contents/"
    "data/mobility/global/google_mobility"
)


@pytest.fixture
def mock_urlopen():
    with patch("mobility.etl.urlopen") as mock_urlopen:
        yield mock_urlopen


@pytest.fixture
def mock_read_csv():
    with patch("polars.read_csv") as mock_read_csv:
        yield mock_read_csv


def test_read_bytes(mock_urlopen):
    # Mock response data
    mock_response = mock_urlopen.return_value.__enter__.return_value
    mock_response.read.return_value = b"mock data"

    # Call the function
    data_url = API_URL
    file_path = "test.csv"
    result = read_bytes(data_url, file_path)

    # Assertions
    mock_urlopen.assert_called_once_with(f"{data_url}{file_path}", context=ANY)
    assert isinstance(result, BytesIO)
