// Fields数据
export type LogFields = Record<string, unknown> | null;

// 单条日志部分
export interface Log {
  source: string;
  host: string;
  app: string;
  pid: string;
  level: string;
  msg: string;
  fields: LogFields;
  /** 发送端声明的时间（RFC 3339 字符串），未提供时为 null */
  time: string | null;
}

// 每条日志包裹的元数据
export interface LogResponse {
  id: number;
  /** 服务端入库时间（RFC 3339 字符串） */
  ingest_time: string;
  remote_ip: string;
  log: Log;
}

// 返回的分页结果
export interface PageResult<T> {
  page: number;
  size: number;
  total: number;
  data: T[];
  has_more?: boolean;
  next_cursor?: string | null;
}
