//! The task display status, ported from `src/Contracts/DisplayStatus.php`.

/// A PHP backed enum: nine cases with these string values, in this order:
/// `pending`, `preparing`, `running`, `awaiting_approval`, `approved`, `failed`, `stopped`,
/// `handed_off`, `merged`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayStatus {
    Pending,
    Preparing,
    Running,
    AwaitingApproval,
    Approved,
    Failed,
    Stopped,
    HandedOff,
    Merged,
}

impl DisplayStatus {
    /// Every case in PHP declaration order (`DisplayStatus::cases()`).
    pub const ALL: [DisplayStatus; 9] = [
        DisplayStatus::Pending,
        DisplayStatus::Preparing,
        DisplayStatus::Running,
        DisplayStatus::AwaitingApproval,
        DisplayStatus::Approved,
        DisplayStatus::Failed,
        DisplayStatus::Stopped,
        DisplayStatus::HandedOff,
        DisplayStatus::Merged,
    ];

    /// The backing string of the case (`->value` in PHP).
    pub fn as_str(self) -> &'static str {
        match self {
            DisplayStatus::Pending => "pending",
            DisplayStatus::Preparing => "preparing",
            DisplayStatus::Running => "running",
            DisplayStatus::AwaitingApproval => "awaiting_approval",
            DisplayStatus::Approved => "approved",
            DisplayStatus::Failed => "failed",
            DisplayStatus::Stopped => "stopped",
            DisplayStatus::HandedOff => "handed_off",
            DisplayStatus::Merged => "merged",
        }
    }

    /// `DisplayStatus::tryFrom`: the case whose backing string equals `value` exactly (case
    /// sensitive, no trimming), or `None`.
    pub fn from_value(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(DisplayStatus::Pending),
            "preparing" => Some(DisplayStatus::Preparing),
            "running" => Some(DisplayStatus::Running),
            "awaiting_approval" => Some(DisplayStatus::AwaitingApproval),
            "approved" => Some(DisplayStatus::Approved),
            "failed" => Some(DisplayStatus::Failed),
            "stopped" => Some(DisplayStatus::Stopped),
            "handed_off" => Some(DisplayStatus::HandedOff),
            "merged" => Some(DisplayStatus::Merged),
            _ => None,
        }
    }
}
