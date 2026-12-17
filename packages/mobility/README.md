# Mobility
Package for generating input files that determine community and workplace mobility.

- ETL functions to process raw mobility data into a format suitable for modeling.
- Functions to generate mobility datasets of relative changes to workplace and community from a baseline.

## Background
This package depends on collecting data from MIDAS Network COVID-19 Google Mobility Archive. Google mobility data describes relative changes in mobility categories from a baseline which is the median observed mobility from January to February 2020 for each day of the week. We average mobility categories related to grocery/pharmacy, transit, and retail/recreation to an aggregate community mobility. We use the workplace mobility category directly.

This mobility data is then transformed through following steps before using in ixa-epi-covid.
1. The relative proportion of the max mobility value is calculated from the mobility $m_t$.
$$
x_t = \frac{m_t}{100} + 1
$$
$$
p_t = \frac{x_t}{\max\limits_t x_t}
$$

2. This is then transformed to the relative reduction in mobility by
$$
r_t = 1 - p_t
$$

3. The relative reduction is then normalized to be between 0 and 1.
$$
n_t = \frac{r_t}{\max\limits_t r_t}
$$

This normalization then allows scaling of the mobility curve to represent more or less mobility reduction while maintaining the shape. This is done when running ixa-epi-covid with a single parameter.

## Getting started

To generate mobility for Indiana, run the following command. This will download and cache the latest google mobility dataset and create the dataset for Indiana community and workplace mobility. The cached file and output files will be written to the `input` folder.

```
uv run python packages/mobility/src/mobility/generate_mobility.py --state Indiana
```
