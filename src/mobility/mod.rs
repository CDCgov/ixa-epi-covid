use ixa::{csv, prelude::*};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::{
    ContextParametersExt, Params, error::ModelError,
    mobility::community_mobility::ContextCommunityMobilityExt,
};

pub mod community_mobility;

#[derive(Debug, Clone)]
pub struct MobilityData {
    pub times: Vec<f64>,
    pub dates: Vec<String>,
    pub values: Vec<f64>,
}

impl MobilityData {
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.times.len() != self.dates.len() || self.times.len() != self.values.len() {
            return Err(ModelError::ModelError(
                "Mobility vectors must have the same length".to_string(),
            ));
        }
        if !self
            .times
            .iter()
            .all(|&time| time.is_finite() && time >= 0.0)
        {
            return Err(ModelError::ModelError(
                "Mobility times must be finite and greater than or equal to zero".to_string(),
            ));
        }
        if !self.times.windows(2).all(|pair| pair[1] - pair[0] == 1.0) {
            return Err(ModelError::ModelError(
                "Mobility times must increase by exactly one".to_string(),
            ));
        }
        if !self.values.iter().all(|value| (-1.0..=0.0).contains(value)) {
            return Err(ModelError::ModelError(
                "Mobility values must be between -1 and 0 inclusive".to_string(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MobilityParameters {
    pub scale: f64,
    pub community_file: PathBuf,
    pub workplace_file: PathBuf,
}
impl MobilityParameters {
    pub fn validate(&self) -> Result<(), ModelError> {
        if !(0.0..=1.0).contains(&self.scale) {
            return Err(ModelError::ModelError(
                "Mobility scale must be between 0 and 1 inclusive".to_string(),
            ));
        }
        Ok(())
    }
}

fn read_mobility_data(file: &PathBuf, scale: f64) -> Result<MobilityData, ModelError> {
    let mut reader = csv::Reader::from_path(file)?;
    let mut raw_record = csv::ByteRecord::new();
    let headers = reader.byte_headers()?.clone();
    let mut times = Vec::new();
    let mut dates = Vec::new();
    let mut values = Vec::new();

    while reader.read_byte_record(&mut raw_record)? {
        let record: (f64, String, f64) = raw_record.deserialize(Some(&headers))?;
        times.push(record.0);
        dates.push(record.1);
        values.push(record.2 * scale);
    }

    Ok(MobilityData {
        times,
        dates,
        values,
    })
}

fn load_community_mobility_data(context: &mut Context) -> Option<MobilityData> {
    let Params { mobility, .. } = context.get_params();
    if let Some(mobility) = mobility {
        let community_mobility =
            read_mobility_data(&mobility.community_file, mobility.scale).unwrap();
        return Some(community_mobility);
    }
    None
}

pub fn init(context: &mut Context) -> Result<(), ModelError> {
    if let Some(community_mobility) = load_community_mobility_data(context) {
        context.set_community_mobility(community_mobility);
    }
    Ok(())
}

#[cfg(test)]
mod test {
    use crate::mobility::{MobilityData, MobilityParameters, load_community_mobility_data};
    use crate::{
        parameters::{GlobalParams, Params},
        rate_fns::load_rate_fns,
    };
    use ixa::prelude::*;
    use std::io::Write;
    use std::path::PathBuf;
    use tempfile::NamedTempFile;

    fn persist_tmp_csv(content: &String) -> PathBuf {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(content.as_bytes()).unwrap();
        let (_file, path) = file.keep().unwrap();
        path
    }

    fn setup_context(scale: f64, community_file: PathBuf, work_file: PathBuf) -> Context {
        let mut context = Context::new();
        let mobility = Some(MobilityParameters {
            scale,
            community_file,
            workplace_file: work_file,
        });

        let parameters = Params {
            max_time: 100.0,
            mobility,
            ..Default::default()
        };
        context.init_random(parameters.seed);
        context
            .set_global_property_value(GlobalParams, parameters)
            .unwrap();
        load_rate_fns(&mut context).unwrap();
        context.set_start_time(-1000.);
        context
    }

    #[test]
    fn test_load_community_mobility() {
        let community_csv = String::from(
            "time,date,value\n0,2020-01-01,-0.1\n1,2020-01-02,-0.2\n2,2020-01-03,-0.3\n",
        );
        let workplace_csv = String::from(
            "time,date,value\n0,2020-01-01,-0.2\n1,2020-01-02,-0.3\n2,2020-01-03,-0.4\n",
        );
        let community_file = persist_tmp_csv(&community_csv);
        let workplace_file = persist_tmp_csv(&workplace_csv);
        let mut context = setup_context(1.0, community_file, workplace_file);

        let expected_mobility_data: MobilityData = MobilityData {
            times: vec![0.0, 1.0, 2.0],
            dates: vec![
                "2020-01-01".to_string(),
                "2020-01-02".to_string(),
                "2020-01-03".to_string(),
            ],
            values: vec![-0.1, -0.2, -0.3],
        };
        let mobility_data = load_community_mobility_data(&mut context).unwrap();
        assert_eq!(mobility_data.times, expected_mobility_data.times);
        assert_eq!(mobility_data.dates, expected_mobility_data.dates);
        assert_eq!(mobility_data.values, expected_mobility_data.values);
    }

    #[test]
    fn test_validate_mobility_data() {
        let valid_data = MobilityData {
            times: vec![0.0, 1.0, 2.0],
            dates: vec![
                "2020-01-01".to_string(),
                "2020-01-02".to_string(),
                "2020-01-03".to_string(),
            ],
            values: vec![-1.0, -0.5, 0.0],
        };
        assert!(valid_data.validate().is_ok());

        for field in ["times", "dates", "values"] {
            let mut data = valid_data.clone();
            match field {
                "times" => {
                    data.times.pop();
                }
                "dates" => {
                    data.dates.pop();
                }
                "values" => {
                    data.values.pop();
                }
                _ => unreachable!(),
            }
            assert!(
                data.validate().is_err(),
                "Accepted mismatched {field} length"
            );
        }

        for times in [
            vec![-1.0, 0.0, 1.0],
            vec![0.0, 1.0, f64::NAN],
            vec![0.0, 1.0, f64::INFINITY],
            vec![f64::NEG_INFINITY, 1.0, 2.0],
            vec![0.0, 1.0, 3.0],
            vec![0.0, 1.0, 1.0],
            vec![2.0, 1.0, 0.0],
            vec![0.0, 0.5, 1.0],
        ] {
            let mut data = valid_data.clone();
            data.times = times;
            assert!(
                data.validate().is_err(),
                "Accepted invalid times: {:?}",
                data.times
            );
        }

        for value in [-1.1, 0.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut data = valid_data.clone();
            data.values[1] = value;
            assert!(data.validate().is_err(), "Accepted invalid value: {value}");
        }
    }

    #[test]
    fn test_validate_mobility_parameters() {
        let mut parameters = MobilityParameters {
            scale: 0.5,
            community_file: PathBuf::from("community.csv"),
            workplace_file: PathBuf::from("workplace.csv"),
        };

        for scale in [0.0, 0.5, 1.0] {
            parameters.scale = scale;
            assert!(
                parameters.validate().is_ok(),
                "Rejected valid scale: {scale}"
            );
        }

        for scale in [-0.1, 1.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            parameters.scale = scale;
            assert!(
                parameters.validate().is_err(),
                "Accepted invalid scale: {scale}"
            );
        }
    }

    #[test]
    fn test_read_mobility_data() {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(
            b"time,date,value\n0,2020-01-01,-1.0\n1,2020-01-02,-0.5\n2,2020-01-03,0.0\n",
        )
        .unwrap();

        let data = super::read_mobility_data(&file.path().to_path_buf(), 0.5).unwrap();

        assert_eq!(data.times, vec![0.0, 1.0, 2.0]);
        assert_eq!(data.dates, vec!["2020-01-01", "2020-01-02", "2020-01-03"]);
        assert_eq!(data.values, vec![-0.5, -0.25, 0.0]);
    }
}
