//! # syslog 报文反序列化
//!
//! 将 syslog 文本报文反序列化为 [`SyslogMessage`]，支持：
//!
//! - RFC 5424：`<PRI>VERSION TIMESTAMP HOSTNAME APP-NAME PROCID MSGID STRUCTURED-DATA MSG`
//! - RFC 3164：`<PRI>TIMESTAMP HOSTNAME TAG[PID]: MSG`
//!
//! 解析器对头部字段只校验结构，不强制 RFC 规定的最大长度，避免丢弃真实设备的
//! 半合规报文；时间戳保留原始字符串，由上层决定如何解析。

use std::{fmt, str::FromStr};

use tracing::debug;

use crate::error::ParseError;

/// RFC 3164 时间戳的固定长度，例如 `Oct 11 22:14:15`。
const RFC3164_TIMESTAMP_LEN: usize = 15;

/// RFC 5424 中 SD-ID 与参数名的最大长度。
const SD_NAME_MAX_LEN: usize = 32;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// syslog 报文的格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyslogFormat {
    /// RFC 5424（带 VERSION 与结构化数据）。
    Rfc5424,
    /// RFC 3164（BSD syslog）。
    Rfc3164,
}

impl SyslogFormat {
    /// 格式名称，便于写入数据库或展示。
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Rfc5424 => "rfc5424",
            Self::Rfc3164 => "rfc3164",
        }
    }
}

/// RFC 5424 定义的严重级别，对应 PRI 的低 3 位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Severity {
    Emergency = 0,
    Alert = 1,
    Critical = 2,
    Error = 3,
    Warning = 4,
    Notice = 5,
    Informational = 6,
    Debug = 7,
}

impl Severity {
    /// 由 PRI 的低 3 位构造严重级别。
    pub const fn from_value(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Emergency,
            1 => Self::Alert,
            2 => Self::Critical,
            3 => Self::Error,
            4 => Self::Warning,
            5 => Self::Notice,
            6 => Self::Informational,
            7 => Self::Debug,
            _ => return None,
        })
    }

    /// 按名称解析严重级别，支持常用长名称与缩写。
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "emergency" | "emerg" => Self::Emergency,
            "alert" => Self::Alert,
            "critical" | "crit" => Self::Critical,
            "error" | "err" => Self::Error,
            "warning" | "warn" => Self::Warning,
            "notice" => Self::Notice,
            "informational" | "info" => Self::Informational,
            "debug" => Self::Debug,
            _ => return None,
        })
    }

    /// 解析严重级别：支持 `0~7` 或名称/缩写。
    pub fn parse(value: &str) -> Option<Self> {
        match value.parse::<u8>() {
            Ok(number) => Self::from_value(number),
            Err(_) => Self::from_name(value),
        }
    }

    /// 严重级别的小写名称，便于展示或写入数据库。
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Emergency => "emergency",
            Self::Alert => "alert",
            Self::Critical => "critical",
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Notice => "notice",
            Self::Informational => "informational",
            Self::Debug => "debug",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// 一个 RFC 5424 结构化数据元素，例如 `[exampleSDID@32473 iut="3"]`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredDataElement {
    /// SD-ID。
    pub id: String,
    /// 参数名与参数值，保留报文顺序。
    pub parameters: Vec<(String, String)>,
}

impl StructuredDataElement {
    /// 按参数名查找参数值，同名参数返回第一个。
    pub fn get(&self, name: &str) -> Option<&str> {
        self.parameters
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// 反序列化后的 syslog 报文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyslogMessage {
    /// 报文格式。
    pub format: SyslogFormat,
    /// 设施（PRI / 8）。
    pub facility: u8,
    /// 严重级别（PRI % 8）。
    pub severity: Severity,
    /// RFC 5424 的 VERSION；RFC 3164 为 `None`。
    pub version: Option<u16>,
    /// 原始时间戳字符串；NILVALUE（`-`）为 `None`。
    pub timestamp: Option<String>,
    /// 主机名。
    pub hostname: Option<String>,
    /// 应用名（RFC 3164 的 TAG）。
    pub app_name: Option<String>,
    /// 进程号（RFC 3164 中 `TAG[PID]` 的 PID）。
    pub process_id: Option<String>,
    /// RFC 5424 的消息 ID（MSGID）。
    pub message_id: Option<String>,
    /// RFC 5424 结构化数据；RFC 3164 为空。
    pub structured_data: Vec<StructuredDataElement>,
    /// 消息正文。
    pub message: Option<String>,
}

impl SyslogMessage {
    /// 反序列化一条 syslog 报文。
    ///
    /// 会自动去掉末尾的 `\r`、`\n`（TCP 分帧残留）。
    pub fn parse(input: &str) -> Result<Self, ParseError> {
        let input = input.trim_end_matches(['\r', '\n']);
        if input.is_empty() {
            return Err(ParseError::Empty);
        }

        let (facility, severity_value, position) = parse_priority(input)?;
        let severity = Severity::from_value(severity_value).ok_or(ParseError::InvalidPriority)?;

        let is_rfc5424 = input
            .as_bytes()
            .get(position)
            .is_some_and(|byte| byte.is_ascii_digit());

        if is_rfc5424 {
            parse_rfc5424(input, position, facility, severity)
        } else {
            parse_rfc3164(input, position, facility, severity)
        }
    }

    /// 从原始字节反序列化；非 UTF-8 字节会以替换字符 `�` 保留在正文中。
    pub fn parse_bytes(input: &[u8]) -> Result<Self, ParseError> {
        Self::parse(&String::from_utf8_lossy(input))
    }
}

impl FromStr for SyslogMessage {
    type Err = ParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::parse(input)
    }
}

impl TryFrom<&str> for SyslogMessage {
    type Error = ParseError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        Self::parse(input)
    }
}

impl TryFrom<&[u8]> for SyslogMessage {
    type Error = ParseError;

    fn try_from(input: &[u8]) -> Result<Self, Self::Error> {
        Self::parse_bytes(input)
    }
}

/// 解析 `<PRI>`，返回 `(facility, severity, 载荷起始位置)`。
fn parse_priority(input: &str) -> Result<(u8, u8, usize), ParseError> {
    if !input.starts_with('<') {
        return Err(ParseError::MissingPriority);
    }

    let end = input.find('>').ok_or(ParseError::InvalidPriority)?;
    let digits = &input[1..end];
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ParseError::InvalidPriority);
    }

    let priority = digits
        .parse::<u16>()
        .map_err(|_| ParseError::InvalidPriority)?;
    if priority > 191 {
        return Err(ParseError::PriorityOutOfRange(priority));
    }

    Ok(((priority / 8) as u8, (priority % 8) as u8, end + 1))
}

/// 解析 RFC 5424 报文。
fn parse_rfc5424(
    input: &str,
    position: usize,
    facility: u8,
    severity: Severity,
) -> Result<SyslogMessage, ParseError> {
    let (version, position) = next_token(input, position, "version")?;
    let version = parse_version(version)?;

    let (timestamp, position) = next_token(input, position, "timestamp")?;
    let timestamp = header_field(timestamp, "timestamp")?;

    let (hostname, position) = next_token(input, position, "hostname")?;
    let hostname = header_field(hostname, "hostname")?;

    let (app_name, position) = next_token(input, position, "app-name")?;
    let app_name = header_field(app_name, "app-name")?;

    let (process_id, position) = next_token(input, position, "procid")?;
    let process_id = header_field(process_id, "procid")?;

    let (message_id, position) = next_token(input, position, "msgid")?;
    let message_id = header_field(message_id, "msgid")?;

    if position >= input.len() {
        return Err(ParseError::MissingHeaderField("structured-data"));
    }

    let (structured_data, position) = parse_structured_data(input, position)?;
    let message = parse_rfc5424_message(input, position)?;

    Ok(SyslogMessage {
        format: SyslogFormat::Rfc5424,
        facility,
        severity,
        version: Some(version),
        timestamp,
        hostname,
        app_name,
        process_id,
        message_id,
        structured_data,
        message,
    })
}

/// 读取一个以空格分隔的头部字段，返回字段与下一个起始位置。
fn next_token<'a>(
    input: &'a str,
    position: usize,
    field: &'static str,
) -> Result<(&'a str, usize), ParseError> {
    let rest = &input[position..];
    if rest.is_empty() {
        return Err(ParseError::MissingHeaderField(field));
    }

    match rest.find(' ') {
        Some(offset) => {
            if offset == 0 {
                return Err(ParseError::InvalidHeaderField(field));
            }
            Ok((&rest[..offset], position + offset + 1))
        }
        None => Ok((rest, input.len())),
    }
}

/// 校验头部字段并处理 NILVALUE（`-`）。
fn header_field(token: &str, field: &'static str) -> Result<Option<String>, ParseError> {
    if token == "-" {
        return Ok(None);
    }
    debug!("{}", token);
    if token.is_empty() {
        return Err(ParseError::InvalidHeaderField(field));
    }
    // 使用utf-8强兼ascii
    // if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
    //     return Err(ParseError::InvalidHeaderField(field));
    // }
    Ok(Some(token.to_owned()))
}

/// 校验 RFC 5424 VERSION：1~3 位数字且不以 0 开头。
fn parse_version(token: &str) -> Result<u16, ParseError> {
    if token.is_empty()
        || token.len() > 3
        || token.starts_with('0')
        || !token.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(ParseError::InvalidVersion);
    }

    token.parse::<u16>().map_err(|_| ParseError::InvalidVersion)
}

/// 读取结构化数据之后的 MSG，并去掉可选的 UTF-8 BOM。
fn parse_rfc5424_message(input: &str, position: usize) -> Result<Option<String>, ParseError> {
    if position == input.len() {
        return Ok(None);
    }

    let rest = input[position..]
        .strip_prefix(' ')
        .ok_or(ParseError::TrailingData)?;
    let rest = rest.strip_prefix('\u{feff}').unwrap_or(rest);

    if rest.is_empty() {
        Ok(None)
    } else {
        Ok(Some(rest.to_owned()))
    }
}

/// 解析 RFC 5424 STRUCTURED-DATA，返回元素列表与结束位置。
fn parse_structured_data(
    input: &str,
    start: usize,
) -> Result<(Vec<StructuredDataElement>, usize), ParseError> {
    let bytes = input.as_bytes();

    if start >= bytes.len() {
        return Err(ParseError::MissingHeaderField("structured-data"));
    }

    // NILVALUE
    if bytes[start] == b'-' {
        return Ok((Vec::new(), start + 1));
    }

    if bytes[start] != b'[' {
        return Err(ParseError::InvalidStructuredData(
            "结构化数据必须以 '-' 或 '[' 开始",
        ));
    }

    let mut position = start;
    let mut elements = Vec::new();

    while position < bytes.len() && bytes[position] == b'[' {
        position += 1;

        let id_start = position;
        while position < bytes.len() && bytes[position] != b' ' && bytes[position] != b']' {
            let byte = bytes[position];
            if !byte.is_ascii_graphic() || byte == b'=' || byte == b'"' {
                return Err(ParseError::InvalidStructuredData("非法的 SD-ID"));
            }
            position += 1;
        }

        if position == id_start || position - id_start > SD_NAME_MAX_LEN {
            return Err(ParseError::InvalidStructuredData("SD-ID 为空或超长"));
        }

        let id = input[id_start..position].to_owned();
        let mut parameters = Vec::new();

        loop {
            if position >= bytes.len() {
                return Err(ParseError::InvalidStructuredData("结构化数据缺少 ']'"));
            }

            match bytes[position] {
                b']' => {
                    position += 1;
                    break;
                }
                b' ' => {
                    position += 1;

                    let name_start = position;
                    while position < bytes.len() && bytes[position] != b'=' {
                        let byte = bytes[position];
                        if !byte.is_ascii_graphic() || byte == b']' || byte == b'"' {
                            return Err(ParseError::InvalidStructuredData("非法的参数名"));
                        }
                        position += 1;
                    }
                    if position == name_start
                        || position - name_start > SD_NAME_MAX_LEN
                        || position >= bytes.len()
                    {
                        return Err(ParseError::InvalidStructuredData(
                            "参数名为空、超长或缺少 '='",
                        ));
                    }

                    let name = input[name_start..position].to_owned();
                    position += 1; // 跳过 '='

                    if position >= bytes.len() || bytes[position] != b'"' {
                        return Err(ParseError::InvalidStructuredData("参数值缺少起始引号"));
                    }
                    position += 1;

                    let mut value = String::new();
                    let mut closed = false;
                    while position < bytes.len() {
                        match bytes[position] {
                            b'"' => {
                                position += 1;
                                closed = true;
                                break;
                            }
                            b'\\' => {
                                position += 1;
                                if position >= bytes.len() {
                                    return Err(ParseError::InvalidStructuredData(
                                        "转义序列不完整",
                                    ));
                                }
                                match bytes[position] {
                                    b'"' | b'\\' | b']' => {
                                        value.push(bytes[position] as char);
                                        position += 1;
                                    }
                                    _ => {
                                        return Err(ParseError::InvalidStructuredData(
                                            "非法的转义字符",
                                        ));
                                    }
                                }
                            }
                            b']' => {
                                return Err(ParseError::InvalidStructuredData(
                                    "参数值缺少结束引号",
                                ));
                            }
                            _ => {
                                let character = input[position..].chars().next().ok_or(
                                    ParseError::InvalidStructuredData("非法的 UTF-8 字符"),
                                )?;
                                value.push(character);
                                position += character.len_utf8();
                            }
                        }
                    }

                    if !closed {
                        return Err(ParseError::InvalidStructuredData("参数值缺少结束引号"));
                    }

                    parameters.push((name, value));
                }
                _ => {
                    return Err(ParseError::InvalidStructuredData("SD-ID 后缺少空格或 ']'"));
                }
            }
        }

        elements.push(StructuredDataElement { id, parameters });
    }

    Ok((elements, position))
}

/// 解析 RFC 3164 报文。
fn parse_rfc3164(
    input: &str,
    position: usize,
    facility: u8,
    severity: Severity,
) -> Result<SyslogMessage, ParseError> {
    let rest = &input[position..];
    if !is_rfc3164_timestamp(rest) {
        return Err(ParseError::UnsupportedFormat);
    }

    let timestamp = rest[..RFC3164_TIMESTAMP_LEN].to_owned();
    let mut position = position + RFC3164_TIMESTAMP_LEN;

    let hostname = if position < input.len() {
        if !input[position..].starts_with(' ') {
            return Err(ParseError::UnsupportedFormat);
        }
        position += 1;

        if position < input.len() {
            let (hostname, next) = next_token(input, position, "hostname")?;
            position = next;
            header_field(hostname, "hostname")?
        } else {
            None
        }
    } else {
        None
    };

    let (app_name, process_id, message) = parse_rfc3164_content(&input[position..]);

    Ok(SyslogMessage {
        format: SyslogFormat::Rfc3164,
        facility,
        severity,
        version: None,
        timestamp: Some(timestamp),
        hostname,
        app_name,
        process_id,
        message_id: None,
        structured_data: Vec::new(),
        message,
    })
}

/// 判断字符串是否以合法的 RFC 3164 时间戳开头（`Mmm dd HH:MM:SS`）。
fn is_rfc3164_timestamp(input: &str) -> bool {
    let bytes = input.as_bytes();
    if bytes.len() < RFC3164_TIMESTAMP_LEN
        || !MONTHS.iter().any(|month| month.as_bytes() == &bytes[..3])
    {
        return false;
    }

    if bytes[3] != b' ' || bytes[6] != b' ' || bytes[9] != b':' || bytes[12] != b':' {
        return false;
    }

    let day = match (bytes[4], bytes[5]) {
        (b' ', ones) if ones.is_ascii_digit() => ones - b'0',
        (tens, ones) if tens.is_ascii_digit() && ones.is_ascii_digit() => {
            (tens - b'0') * 10 + (ones - b'0')
        }
        _ => return false,
    };
    if !(1..=31).contains(&day) {
        return false;
    }

    two_digit(bytes[7], bytes[8], 23)
        && two_digit(bytes[10], bytes[11], 59)
        && two_digit(bytes[13], bytes[14], 59)
}

/// 校验两个 ASCII 数字组成的值不超过 `max`。
fn two_digit(tens: u8, ones: u8, max: u8) -> bool {
    tens.is_ascii_digit() && ones.is_ascii_digit() && (tens - b'0') * 10 + (ones - b'0') <= max
}

/// 解析 RFC 3164 中 `TAG[PID]: MSG` 部分。
fn parse_rfc3164_content(rest: &str) -> (Option<String>, Option<String>, Option<String>) {
    if rest.is_empty() {
        return (None, None, None);
    }

    let Some((tag, raw_message)) = rest.split_once(':') else {
        return (None, None, Some(rest.to_owned()));
    };

    let (app_name, process_id) = match tag.rsplit_once('[') {
        Some((name, pid)) if pid.ends_with(']') => (name, Some(&pid[..pid.len() - 1])),
        _ => (tag, None),
    };

    let app_name = if app_name.is_empty() || app_name == "-" {
        None
    } else {
        Some(app_name.to_owned())
    };

    let process_id = match process_id {
        Some(pid) if !pid.is_empty() => Some(pid.to_owned()),
        _ => None,
    };

    let message = raw_message.strip_prefix(' ').unwrap_or(raw_message);
    let message = if message.is_empty() {
        None
    } else {
        Some(message.to_owned())
    };

    (app_name, process_id, message)
}
