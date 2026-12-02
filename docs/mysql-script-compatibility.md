# MySQL script compatibility scope

The earlier MySQL 4.1 SkillTool migration proposal is withdrawn. Supported direction is same-version import or import into a newer MySQL server; newer versions do not guarantee cross-major syntax/collation compatibility.

Native file import freezes the input and uses one mysql process/session with reconnect disabled and no force/continue-on-error option. Standard mysqldump source-version headers are compared numerically against SELECT VERSION() before writes. Missing source headers do not establish a source version and cannot certify compatibility.

The shared MySQL splitter handles DELIMITER directives, including indentation and case differences, preserving compound routine bodies. Bounded MySQL attachment indexes reuse it and rebuild older indexes. The guarded Note execution classifier still rejects unsupported routine/dynamic SQL; use native whole-file import instead of skipping statements.

No global trust setting is modified. No business SQL is executed by verification. Actual MySQL 5.7 routine import remains unverified.

## Whole-file import route

The SQL attachment More menu exposes native whole-file import using the cell connection/database and the saved attachment. This opens the existing transfer review dialog; it does not execute immediately. SQL file paths can also be selected by dropping one .sql file onto the import file field. Dependent dynamic statements/routines remain rejected by the Note per-statement validator; the UI directs users to whole-file import instead of recommending skips. One native mysql process executes the frozen file, with reconnect disabled and no force flag. MySQL server permissions still apply.


Modern MySQL native-client discovery now rejects legacy 5.x and MariaDB tools instead of selecting the first executable beside the compatibility DLL. Legacy connections retain their explicit 5.1/5.6 rules. Error 2059 diagnostics expose only an allowlisted plugin name, numeric code and safe stage context; no raw error or credential values. Native discovery changes do not validate a real account or install a complete modern client distribution.


### 内置导出与外部客户端

设置 → 数据库 → 驱动 → MySQL 详情可保存最多 8 组客户端目录及一个默认版本；未指定时现代 MySQL 的 SQL 文件导出使用内置协议，不要求 PATH 存在 mysql／mysqldump。查询驱动与原生导入的客户端选择保持独立；配置只保存目录引用及已探测的版本，移除不删除文件，也不修改 PATH。导出窗口创建时冻结默认客户端，后续修改设置不改变当前任务。显式外部工具失败后不自动改用内置通路。

内置导出首期覆盖普通表 DDL 与 InnoDB 数据；列出范围内遇到视图、已选择的触发器／过程／事件、空间字段或非 InnoDB 数据时明确拒绝，不静默漏导。普通表 DDL 使用 IF NOT EXISTS，不自动同步已有表结构。数据使用同会话 REPEATABLE READ 一致性快照及流式读取，恢复字段字符集，二进制用十六进制；数值、日期、JSON 转文本后编码，生成列不写入，DEFAULT_GENERATED 字段正常导出。源时区固定 UTC，脚本暂存并恢复目标会话时区、sql_mode 和外键检查，保留自增零值。每字段最多 16 MiB，最多 20000 张表；超限、取消、超时、结构变更均不发布半成品。

外部客户端目录识别目录本身或 bin 下配套 mysql/mysqldump，验证 Oracle MySQL 8.x／9.x 版本，兼容性仍需实际目标连接预检。官方版本下载入口打开 MySQL 8.0／8.4 页面，用户下载 ZIP 并解压后选择目录；尚未提供 SHA256 固定清单校验的托管自动下载，不自动安装服务器。旧版 5.1 兼容库仍按原规则管理，不混作现代导出客户端；原独立入口合并至同一 MySQL 详情中的旧版连接兼容区域。

异常消息与失败结果保留【详情】，可复制任务 ID、应用版本、阶段及允许输出的 SQLSTATE／错误码；不包含凭据、连接 URL、SQL 正文、记录值或原始服务端错误。
