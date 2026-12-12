//! What a run's journal says about it, worked out when somebody asks.
//!
//! Every function takes the journal's entries and nothing else: no file, no clock. The
//! run, the dashboard and the tracker all read a run through these functions, so a run's
//! status, result and receipts are stored nowhere but in the entries themselves.
