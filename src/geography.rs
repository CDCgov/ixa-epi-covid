use std::fmt;

use ixa::Context;
use ixa::core_epi::prelude::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::disease::Region;
use crate::pop_reader::{FIPSCode, parser::parse_fips_state_county_id, states::USState};

/// Geographic scope for an intervention, deserialized from `"all"`, a 2-digit state FIPS
/// code (e.g. `"56"`), or a 5-digit county FIPS code (e.g. `"18097"`).
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Hash)]
pub enum RegionSpec {
    #[default]
    All,
    State(USState),
    County(FIPSCode),
}

impl RegionSpec {
    /// Resolves to `Some(region_id)` if this is a state/county present in `context`,
    /// or `None` for `RegionSpec::All` or an absent region.
    #[must_use]
    pub fn to_region_id(self, context: &Context) -> Option<RegionId> {
        match self {
            Self::All => None,
            Self::State(state) => context.region_by_key(None, state.encode()),
            Self::County(fips) => {
                let state = context.region_by_key(None, fips.state_code())?;
                context.region_by_key(Some(state), fips.county_code())
            }
        }
    }

    /// Resolves to `Some(region_id)` (creating it if absent), or `None` for `RegionSpec::All`.
    pub fn get_or_create_region_id(self, context: &mut Context) -> Option<RegionId> {
        match self {
            Self::All => None,
            Self::State(state) => Some(context.region_for_key(Region::State, None, state.encode())),
            Self::County(fips) => {
                let state = context.region_for_key(Region::State, None, fips.state_code());
                Some(context.region_for_key(Region::County, Some(state), fips.county_code()))
            }
        }
    }
}

impl fmt::Display for RegionSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::All => f.write_str("all"),
            Self::State(state) => write!(f, "{:02}", state.encode()),
            Self::County(fips) => write!(f, "{:02}{:03}", fips.state_code(), fips.county_code()),
        }
    }
}

impl Serialize for RegionSpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for RegionSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        if raw.eq_ignore_ascii_case("all") {
            return Ok(Self::All);
        }
        match raw.len() {
            1 | 2 => {
                let state_code = raw
                    .parse::<u8>()
                    .map_err(|_| de::Error::custom(format!("invalid state FIPS code: {raw}")))?;
                let us_state = USState::decode(state_code).map_err(|error| {
                    de::Error::custom(format!("invalid US state code {raw}: {error:?}"))
                })?;
                Ok(Self::State(us_state))
            }
            5 => {
                let (rest, fips_code) =
                    parse_fips_state_county_id(raw.as_bytes()).map_err(|error| {
                        de::Error::custom(format!("invalid county FIPS code {raw}: {error:?}"))
                    })?;
                if !rest.is_empty() {
                    return Err(de::Error::custom("unexpected data after FIPS county code"));
                }
                Ok(Self::County(fips_code))
            }
            _ => Err(de::Error::custom(format!(
                "region must be \"all\", a 2-digit state FIPS code, or a 5-digit county FIPS code; got {raw:?}"
            ))),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_deserialize_region_spec() {
        let all: RegionSpec = serde_json::from_str(r#""all""#).unwrap();
        assert_eq!(all, RegionSpec::All);

        let state: RegionSpec = serde_json::from_str(r#""56""#).unwrap();
        assert_eq!(state, RegionSpec::State(USState::WY));

        let county: RegionSpec = serde_json::from_str(r#""01001""#).unwrap();
        assert_eq!(
            county,
            RegionSpec::County(parse_fips_state_county_id(b"01001").unwrap().1)
        );
    }
}
