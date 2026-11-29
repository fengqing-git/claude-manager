//! A team's budgets in its dispatch policy (`docs/team-dispatch.md`〈預算〉): hours of task runs a
//! day and tasks 監工 may hand out in one goal. `teams.setDispatchPolicy` checks and sets them
//! here; the scheduler and 監工's tools hold to them (`crate::team::budget`).

use cm_proto::{
    ApiError, MAX_DAILY_RUN_HOURS, MAX_GOAL_TASKS, SetTeamDispatchPolicy, TeamDispatchPolicy,
};

/// Refuses a budget out of range; 0 is allowed and removes the limit.
pub(crate) fn check(params: &SetTeamDispatchPolicy) -> Result<(), ApiError> {
    for (field, value, limit) in [
        ("dailyRunHours", params.daily_run_hours, MAX_DAILY_RUN_HOURS),
        ("goalMaxTasks", params.goal_max_tasks, MAX_GOAL_TASKS),
    ] {
        if let Some(value) = value
            && value > limit
        {
            return Err(
                ApiError::invalid_request(format!("{field} is 0 (no limit) to {limit}"))
                    .with_param("field", field)
                    .with_param("reason", "out_of_range")
                    .with_param("limit", limit),
            );
        }
    }
    Ok(())
}

/// Sets the budgets given; 0 removes that limit.
pub(crate) fn apply(
    policy: &mut TeamDispatchPolicy,
    daily_run_hours: Option<u32>,
    goal_max_tasks: Option<u32>,
) {
    if let Some(hours) = daily_run_hours {
        policy.daily_run_hours = (hours > 0).then_some(hours);
    }
    if let Some(tasks) = goal_max_tasks {
        policy.goal_max_tasks = (tasks > 0).then_some(tasks);
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn params(daily_run_hours: Option<u32>, goal_max_tasks: Option<u32>) -> SetTeamDispatchPolicy {
        SetTeamDispatchPolicy {
            team: "gaaaaa".into(),
            cost: None,
            allow_borrowing: None,
            cross_review: None,
            lead_does_small: None,
            lead_max_minutes: None,
            max_running: None,
            daily_run_hours,
            goal_max_tasks,
        }
    }

    #[test]
    fn budgets_are_bounded_and_zero_removes_them() {
        assert!(check(&params(Some(1000), Some(2000))).is_ok());
        let hours = check(&params(Some(1001), None)).unwrap_err();
        assert_eq!(hours.params["field"], "dailyRunHours");
        assert_eq!(hours.params["limit"], "1000");
        let tasks = check(&params(None, Some(2001))).unwrap_err();
        assert_eq!(tasks.params["reason"], "out_of_range");

        let mut policy = TeamDispatchPolicy::default();
        apply(&mut policy, Some(8), Some(40));
        assert_eq!(
            (policy.daily_run_hours, policy.goal_max_tasks),
            (Some(8), Some(40))
        );
        apply(&mut policy, None, Some(0));
        assert_eq!(
            (policy.daily_run_hours, policy.goal_max_tasks),
            (Some(8), None)
        );
        apply(&mut policy, Some(0), None);
        assert_eq!(policy.daily_run_hours, None);
    }
}
