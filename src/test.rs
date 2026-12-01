#[cfg(test)]
mod constant {
    use crate::constant;
    #[test]
    fn test_addr() {
        let addr = if cfg!(debug_assertions) {
            "127.0.0.1"
        } else {
            "0.0.0.0"
        };

        assert_eq!(addr, constant::ADDR)
    }
}
