use ixa::prelude::*;

use crate::mobility::MobilityData;

pub trait ContextCommunityMobilityExt: PluginContext {
    fn set_community_mobility(&mut self, mobility: MobilityData) {
        println!("Setting community mobility: {:?}", mobility);
    }
}

impl ContextCommunityMobilityExt for Context {}
