const MAIN_THREAD_NAME: &str = "main";

pub fn is_main_thread() -> bool {
    std::thread::current().name() == Some(MAIN_THREAD_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_thread_is_detected_by_the_runtime_thread_name() {
        let on_named_main = std::thread::Builder::new()
            .name(MAIN_THREAD_NAME.to_owned())
            .spawn(is_main_thread)
            .unwrap()
            .join()
            .unwrap();
        let on_worker = std::thread::Builder::new()
            .name("worker".to_owned())
            .spawn(is_main_thread)
            .unwrap()
            .join()
            .unwrap();
        assert!(on_named_main);
        assert!(!on_worker);
    }
}
