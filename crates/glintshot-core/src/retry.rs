use crate::clipboard::ClipboardError;

pub fn retry_busy<T>(
    sleep: &dyn Fn(u64),
    delays_ms: &[u64],
    mut op: impl FnMut() -> Result<T, ClipboardError>,
) -> Result<T, ClipboardError> {
    for delay in delays_ms {
        match op() {
            Err(ClipboardError::Busy) => sleep(*delay),
            settled => return settled,
        }
    }
    op()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const DELAYS: [u64; 4] = [10, 20, 40, 80];

    fn run(outcomes: &[Result<u8, ClipboardError>]) -> (Result<u8, ClipboardError>, Vec<u64>) {
        let sleeps = RefCell::new(Vec::new());
        let mut left = outcomes.iter().cloned();
        let result = retry_busy(&|ms| sleeps.borrow_mut().push(ms), &DELAYS, || {
            left.next().unwrap()
        });
        assert_eq!(left.len(), 0);
        (result, sleeps.into_inner())
    }

    #[test]
    fn a_clipboard_that_stays_busy_is_tried_five_times() {
        let busy = || Err(ClipboardError::Busy);
        assert_eq!(
            run(&[busy(), busy(), busy(), busy(), busy()]),
            (busy(), DELAYS.to_vec())
        );
    }

    #[test]
    fn the_retry_stops_at_a_success_and_at_every_other_error() {
        let busy = || Err(ClipboardError::Busy);
        assert_eq!(run(&[busy(), busy(), Ok(7)]), (Ok(7), vec![10, 20]));
        assert_eq!(
            run(&[busy(), Err(ClipboardError::WriteRejected)]),
            (Err(ClipboardError::WriteRejected), vec![10])
        );
        assert_eq!(run(&[Ok(7)]), (Ok(7), Vec::new()));
    }
}
