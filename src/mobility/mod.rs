use ixa::calendar;
use ixa::calendar::Date;
use ixa::{csv, prelude::*};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::{
    ContextParametersExt, Params, error::ModelError,
    mobility::community_mobility::ContextCommunityMobilityExt,
};

pub mod community_mobility;

#[calendar]
#[derive(Debug, Clone)]
pub struct MobilityData {
    pub dates: Vec<Date>,
    pub values: Vec<f64>,
}

impl MobilityData {
    pub fn validate(&self, max_time: f64, start_date: Date) -> Result<(), ModelError> {
        if self.dates.len() != self.values.len() {
            return Err(ModelError::ModelError(
                "Mobility vectors must have the same length".to_string(),
            ));
        }
        if !self.dates.windows(2).all(|pair| pair[1] > pair[0]) {
            return Err(ModelError::ModelError(
                "Mobility dates must be strictly increasing".to_string(),
            ));
        }
        if self
            .dates
            .iter()
            .max()
            .is_some_and(|date| *date < start_date)
        {
            return Err(ModelError::ModelError(
                "Mobility dates must not be before the start date".to_string(),
            ));
        }
        let end_date = Date::date_at(start_date, max_time)
            .ok_or_else(|| ModelError::ModelError("Invalid simulation end date".to_string()))?;
        if self.dates.iter().max().is_some_and(|date| *date < end_date) {
            return Err(ModelError::ModelError(
                "Mobility dates must cover the full simulation horizon".to_string(),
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

fn read_mobility_data(
    file: &PathBuf,
    scale: f64,
    start_date: Date,
) -> Result<MobilityData, ModelError> {
    let mut reader = csv::Reader::from_path(file)?;
    let mut raw_record = csv::ByteRecord::new();
    let headers = reader.byte_headers()?.clone();
    let mut dates = Vec::new();
    let mut values = Vec::new();

    while reader.read_byte_record(&mut raw_record)? {
        let record: (Date, f64) = raw_record.deserialize(Some(&headers))?;
        if record.0 >= start_date {
            dates.push(record.0);
            values.push(record.1 * scale);
        }
    }

    Ok(MobilityData { dates, values })
}

fn load_community_mobility_data(context: &mut Context) -> Option<(MobilityData, Date)> {
    let Params {
        start_date,
        mobility,
        ..
    } = context.get_params();
    if let Some(mobility) = mobility {
        let community_mobility =
            read_mobility_data(&mobility.community_file, mobility.scale, *start_date).unwrap();
        return Some((community_mobility, *start_date));
    }
    None
}

pub fn init(context: &mut Context) -> Result<(), ModelError> {
    if let Some((community_mobility, start_date)) = load_community_mobility_data(context) {
        community_mobility.validate(context.get_params().max_time, start_date)?;
        context.set_community_mobility(community_mobility, start_date);
    }
    Ok(())
}

#[cfg(test)]
mod test {
    use crate::mobility::{
        MobilityData, MobilityParameters, load_community_mobility_data, read_mobility_data,
    };
    use crate::{
        parameters::{GlobalParams, Params},
        rate_fns::load_rate_fns,
    };
    use ixa::calendar::Date;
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
            start_date: Date::new(2020, 1, 1).unwrap(),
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
        let community_csv =
            String::from("date,value\n2020-01-01,-0.1\n2020-01-02,-0.2\n2020-01-03,-0.3\n");
        let workplace_csv =
            String::from("date,value\n2020-01-01,-0.2\n2020-01-02,-0.3\n2020-01-03,-0.4\n");
        let community_file = persist_tmp_csv(&community_csv);
        let workplace_file = persist_tmp_csv(&workplace_csv);
        let mut context = setup_context(1.0, community_file, workplace_file);

        let expected_mobility_data: MobilityData = MobilityData {
            dates: vec![
                Date::new(2020, 1, 1).unwrap(),
                Date::new(2020, 1, 2).unwrap(),
                Date::new(2020, 1, 3).unwrap(),
            ],
            values: vec![-0.1, -0.2, -0.3],
        };
        let (mobility_data, _start_date) = load_community_mobility_data(&mut context).unwrap();
        assert_eq!(mobility_data.dates, expected_mobility_data.dates);
        assert_eq!(mobility_data.values, expected_mobility_data.values);
    }

    #[test]
    fn test_validate_mobility_data() {
        let start_date = Date::new(2020, 1, 1).unwrap();
        let max_time = 2.0;
        let valid_data = MobilityData {
            dates: vec![
                Date::new(2020, 1, 1).unwrap(),
                Date::new(2020, 1, 2).unwrap(),
                Date::new(2020, 1, 3).unwrap(),
            ],
            values: vec![-1.0, -0.5, 0.0],
        };
        assert!(valid_data.validate(max_time, start_date).is_ok());

        for field in ["dates", "values"] {
            let mut data = valid_data.clone();
            match field {
                "dates" => {
                    data.dates.pop();
                }
                "values" => {
                    data.values.pop();
                }
                _ => unreachable!(),
            }
            assert!(
                data.validate(max_time, start_date).is_err(),
                "Accepted mismatched {field} length"
            );
        }

        for days in [[1, 1, 3], [1, 3, 3], [3, 2, 1], [1, 3, 2]] {
            let mut data = valid_data.clone();
            data.dates = days
                .into_iter()
                .map(|day| Date::new(2020, 1, day).unwrap())
                .collect();
            assert!(
                data.validate(max_time, start_date).is_err(),
                "Accepted invalid dates: {:?}",
                data.dates
            );
        }

        assert!(
            valid_data
                .validate(0.0, Date::new(2020, 1, 4).unwrap())
                .is_err(),
            "Accepted dates entirely before the start date"
        );
        assert!(
            valid_data.validate(3.0, start_date).is_err(),
            "Accepted dates that do not cover the full simulation horizon"
        );

        let mut spaced_data = valid_data.clone();
        spaced_data.dates[2] = Date::new(2020, 1, 4).unwrap();
        assert!(
            spaced_data.validate(3.0, start_date).is_ok(),
            "Rejected strictly increasing dates with a gap"
        );

        for value in [-1.1, 0.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut data = valid_data.clone();
            data.values[1] = value;
            assert!(
                data.validate(max_time, start_date).is_err(),
                "Accepted invalid value: {value}"
            );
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
        file.write_all(b"date,value\n2020-01-01,-1.0\n2020-01-02,-0.5\n2020-01-03,0.0\n")
            .unwrap();
        let start_date = Date::new(2020, 1, 1).unwrap();
        let data = read_mobility_data(&file.path().to_path_buf(), 0.5, start_date).unwrap();

        assert_eq!(
            data.dates,
            vec![
                Date::new(2020, 1, 1).unwrap(),
                Date::new(2020, 1, 2).unwrap(),
                Date::new(2020, 1, 3).unwrap()
            ]
        );
        assert_eq!(data.values, vec![-0.5, -0.25, 0.0]);
    }

    #[test]
    fn test_read_mobility_data_later_start_date() {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(b"date,value\n2020-01-01,-1.0\n2020-01-02,-0.5\n2020-01-03,0.0\n")
            .unwrap();
        let start_date = Date::new(2020, 1, 3).unwrap();
        let data = read_mobility_data(&file.path().to_path_buf(), 0.5, start_date).unwrap();

        assert_eq!(data.dates, vec![Date::new(2020, 1, 3).unwrap()]);
        assert_eq!(data.values, vec![0.0]);
    }
}
