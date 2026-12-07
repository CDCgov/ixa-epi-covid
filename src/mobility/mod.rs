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

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MobilityParameters {
    pub scale: f64,
    pub community_file: PathBuf,
    pub workplace_file: PathBuf,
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

fn load_community_mobility_data(context: &mut Context) -> Result<MobilityData, ModelError> {
    let Params { mobility, .. } = context.get_params();
    if let Some(mobility) = mobility {
        let community_mobility = read_mobility_data(&mobility.community_file, mobility.scale)?;
        return Ok(community_mobility);
    }
    Err(ModelError::ModelError(
        "Mobility data not available.".to_string(),
    ))
}

pub fn init(context: &mut Context) -> Result<(), ModelError> {
    let community_mobility = load_community_mobility_data(context)?;
    context.set_community_mobility(community_mobility);
    Ok(())
}

// fn read_importation_schedule(
//     context: &mut Context,
//     importations_file: PathBuf,
// ) -> Result<(), ModelError> {
//     let mut reader = csv::Reader::from_path(importations_file)?;
//     let mut raw_record = csv::ByteRecord::new();
//     let headers = reader.byte_headers()?.clone();

//     while reader.read_byte_record(&mut raw_record)? {
//         let record: ImportationRecord = raw_record.deserialize(Some(&headers))?;
//         plan_importations(context, record.imported_infections, record.time);
//     }
//     Ok(())
// }

// fn load_importation_timeseries(context: &mut Context) -> Result<(), ModelError> {
//     let Params {
//         imported_cases_timeseries,
//         ..
//     } = context.get_params();
//     if imported_cases_timeseries.include {
//         if let Some(filename) = &imported_cases_timeseries.filename {
//             read_importation_schedule(context, filename.clone())?;
//         } else {
//             return Err(ModelError::ModelError(
//                 "Importation from file is turned on but no filename was provided.".to_string(),
//             ));
//         }
//     }
//     Ok(())
// }
