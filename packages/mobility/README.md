# Mobility
Package for generating input files that determine community and workplace mobility.

- ETL functions to process raw mobility data into a format suitable for modeling.
- Functions to generate mobility datasets of relative changes to workplace and community from a baseline.

## Background
This package depends on collecting data from MIDAS Network COVID-19 Google Mobility Archive. Google mobility data describes relative changes in mobility categories from a baseline which is the median observed mobility from January to February 2020 for each day of the week. We average mobility categories related to grocery/pharmacy, transit, and retail/recreation to an aggregate community mobility. Mobility data is normalized between 0 and 1, so it can be scaled within ixa-epi-covid.

## Getting started

To generate mobility for Indiana, run the following command. This will download and cache the latest google mobility dataset and create the dataset for Indiana community and workplace mobility. The cached file and output files will be written to the `input` folder. 

```
uv run python packages/mobility/src/mobility/generate_mobility.py --state Indiana
```
