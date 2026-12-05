use std::cell::RefCell;
use std::rc::Rc;

use ixa::{ExecutionPhase, HashMap, prelude::*};
use serde::{Deserialize, Serialize};

use crate::error::ModelError;
use crate::interventions::{reported_policies, subscribe_slot_counts};

#[derive(Serialize, Clone, PartialEq, Debug, Deserialize)]
struct InterventionReport {
    t: f64,
    age: u8,
    policy: String,
    count: usize,
}

define_report!(InterventionReport);

pub fn init(context: &mut Context, file_name: &str, period: f64) -> Result<(), ModelError> {
    context.add_report::<InterventionReport>(file_name)?;

    let policies = reported_policies(context);
    let counts: Rc<RefCell<HashMap<(u8, String), usize>>> =
        Rc::new(RefCell::new(HashMap::default()));

    for (policy_name, slot, _symptom_gated) in policies {
        let counts_clone = Rc::clone(&counts);
        subscribe_slot_counts(context, slot, move |_ctx, age, delta| {
            let mut map = counts_clone.borrow_mut();
            let entry = map.entry((age, policy_name.clone())).or_insert(0);
            *entry = entry.saturating_add_signed(delta);
        });
    }

    context.add_periodic_plan_with_phase(
        period,
        move |ctx: &mut Context| {
            let t = ctx.get_current_time();
            for ((age, policy), &count) in counts.borrow().iter() {
                if count > 0 {
                    ctx.send_report(InterventionReport {
                        t,
                        age: *age,
                        policy: policy.clone(),
                        count,
                    });
                }
            }
        },
        ExecutionPhase::Last,
    );

    Ok(())
}
