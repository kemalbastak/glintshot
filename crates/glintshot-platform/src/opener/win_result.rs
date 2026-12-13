use glintshot_core::errors::PlatformError;

use super::OPEN_URL;

const LAST_ERROR: isize = 32;

pub fn opened(result: isize) -> Result<(), PlatformError> {
    if result > LAST_ERROR {
        Ok(())
    } else {
        Err(PlatformError::Os {
            operation: OPEN_URL,
            code: result as i64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_of_32_or_less_is_an_error() {
        assert_eq!(opened(33), Ok(()));
        for code in [0, 31, 32] {
            assert_eq!(
                opened(code),
                Err(PlatformError::Os {
                    operation: OPEN_URL,
                    code: code as i64
                })
            );
        }
    }
}
