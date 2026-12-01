//! 数据模型模块
#[derive(Debug, toasty::Model)]
pub struct User {
    #[key]
    #[auto]
    id: u64,
    name: String,
}
