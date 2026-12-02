# MySQL script compatibility scope

The earlier MySQL 4.1 SkillTool migration proposal is withdrawn. Supported direction is same-version import or import into a newer MySQL server; newer versions do not guarantee cross-major syntax/collation compatibility.

Native file import freezes the input and uses one mysql process/session with reconnect disabled and no force/continue-on-error option. Standard mysqldump source-version headers are compared numerically against SELECT VERSION() before writes. Missing source headers do not establish a source version and cannot certify compatibility.

The shared MySQL splitter handles DELIMITER directives, including indentation and case differences, preserving compound routine bodies. Bounded MySQL attachment indexes reuse it and rebuild older indexes. The guarded Note execution classifier still rejects unsupported routine/dynamic SQL; use native whole-file import instead of skipping statements.

No global trust setting is modified. No business SQL is executed by verification. Actual MySQL 5.7 routine import remains unverified.

## Whole-file import route

The SQL attachment More menu exposes native whole-file import using the cell connection/database and the saved attachment. This opens the existing transfer review dialog; it does not execute immediately. SQL file paths can also be selected by dropping one .sql file onto the import file field. Dependent dynamic statements/routines remain rejected by the Note per-statement validator; the UI directs users to whole-file import instead of recommending skips. One native mysql process executes the frozen file, with reconnect disabled and no force flag. MySQL server permissions still apply.


Modern MySQL native-client discovery now rejects legacy 5.x and MariaDB tools instead of selecting the first executable beside the compatibility DLL. Legacy connections retain their explicit 5.1/5.6 rules. Error 2059 diagnostics expose only an allowlisted plugin name, numeric code and safe stage context; no raw error or credential values. Native discovery changes do not validate a real account or install a complete modern client distribution.


### 内置导出与外部客户端

设置 → 数据库 → 驱动 → MySQL 详情可保存最多 8 组客户端目录及一个默认版本；未指定时现代 MySQL 的 SQL 文件导出使用内置协议，不要求 PATH 存在 mysql／mysqldump。连接查询驱动与客户端工具独立；导入／导出／连接传输冻结当前明确选择的工具目录，配置只保存目录引用及已探测的版本，移除不删除文件，也不修改 PATH。导出窗口创建时冻结默认客户端，后续修改设置不改变当前任务。显式外部工具失败后不自动改用内置通路。

内置导出首期覆盖普通表 DDL 与 InnoDB 数据；列出范围内遇到视图、已选择的触发器／过程／事件、空间字段或非 InnoDB 数据时明确拒绝，不静默漏导。普通表 DDL 使用 IF NOT EXISTS，不自动同步已有表结构。数据使用同会话 REPEATABLE READ 一致性快照及流式读取，恢复字段字符集，二进制用十六进制；数值、日期、JSON 转文本后编码，生成列不写入，DEFAULT_GENERATED 字段正常导出。源时区固定 UTC，脚本暂存并恢复目标会话时区、sql_mode 和外键检查，保留自增零值。每字段最多 16 MiB，最多 20000 张表；超限、取消、超时、结构变更均不发布半成品。

外部客户端目录识别目录本身或 bin 下配套 mysql/mysqldump，验证 Oracle MySQL 8.x／9.x 版本，兼容性仍需实际目标连接预检。官方版本下载入口打开 MySQL 8.0／8.4 页面，用户下载 ZIP 并解压后选择目录；尚未提供 SHA256 固定清单校验的托管自动下载，不自动安装服务器。旧版 5.1 兼容库仍按原规则管理，不混作现代导出客户端；原独立入口合并至同一 MySQL 详情中的旧版连接兼容区域。

异常消息与失败结果保留【详情】，可复制任务 ID、应用版本、阶段及允许输出的 SQLSTATE／错误码；不包含凭据、连接 URL、SQL 正文、记录值或原始服务端错误。


### 连接间同步与目标表策略

现代 MySQL 未配置外部客户端时，文件导入、导出、连接间结构／数据传输及复制新库统一使用内置连接通路；显式配置外部客户端时保持外部通路，不在失败后自动切换。源与目标为同一服务器同一库时拒绝，已知来源版本高于目标时拒绝。PostgreSQL 原有 psql／pg_dump 依赖保留；SQLite、ClickHouse 保留原生适配器；旧版 MySQL 跨连接／文件导入不误报为现代客户端缺失。

“结构＋数据”的目标表处理提供“仅创建缺失表／同步结构后写入数据／删除并重建所选表”。现有表结构不匹配时第一种停止；第二种复用结构对比和普通索引差异生成器，DROP／MODIFY／CHANGE、主键、唯一索引及非空变更默认不授权，需明确勾选风险并重新预览。生成不完整的差异不执行。第三种在读取来源数据到磁盘暂存、目标权限和外键预检完成后才删除所选旧表；角色授权无法明确确认时不冒险删除。删除或 DDL 无法整体回滚，不自动重试，不删除失败的新库。

结构预览包含原始来源／目标 DDL 和冻结 SQL，执行前及来源暂存后重新核对；变化即停止。数据按字段名写入，普通表依赖按父表优先排序，来源数据输出遵循同一顺序。循环、自引用数据或跨库／缺失依赖要求人工处理；重建含外键关系时保守拒绝，不自动禁用外键。仅数据支持追加、主键更新插入和明确清空后导入；主键策略不满足时拒绝而不静默改为追加。内置目标数据使用 InnoDB 事务；清空使用可回滚 DELETE 而非 TRUNCATE，不重置分配计数器。DDL、已提交写入和非事务副作用不承诺整体回滚。

内置 SQL 文件导入复用磁盘索引、原始语句及同一会话，保留变量、动态 SQL 和完整过程体，不因为 Note 分类“不支持”而跳过；在任何执行前拒绝 SOURCE／SYSTEM／CONNECT 和本地数据文件命令。结束时以事务特征探测确认无未提交事务，发现后回滚剩余事务并报错；不依赖 MariaDB 专用事务状态变量，也不修改全局信任参数。脚本上限 512 MiB，单语句遵守现有索引限制；超限明确使用外部通路或分批。异常通知和结果区共用包含上级脱敏提示的详情文本。


同类路径核对：MySQL 文件导出、已有库传输、复制新库、仅数据传输、SQL 文件导入和“恢复到新库”预检均已排查外部命令依赖；未指定客户端时走内置通路，明确指定工具后不自动切换。PostgreSQL 仍依赖其显式外部工具；SQLite／ClickHouse 保持原适配器。MySQL 不同兼容实现之间不自动转换 SQL 方言。

结构迁移中的普通旧索引删除仅在本次有冻结预览与风险授权时提出；普通结构对比默认仍保留额外索引。生成顺序为删除要替换的普通索引、字段变更、创建新索引，新增字段上的索引依据变更后的字段集合校验。受保护主键、唯一索引、外键及无法完整生成的差异仍要求人工处理。

仅数据按字段名校验类型、字符集、排序规则和完整主键；可保留满足默认值／可空／生成列等条件的目标独有字段，更新时不将这些字段重置为默认值。来源字段快照在暂存前后核对；写入事务中先取得目标表元数据锁，再重新校验字段与唯一索引，避免传输期间结构变更造成错误映射。数据事务失败会回滚已写入的 InnoDB 数据，DDL、提交结果未知及非事务副作用不承诺整体回滚。

内置导出按所选分批行数生成多值 INSERT，并将单批 SQL 约束在约 512 KiB（单行较大时独立输出）；字段仍使用类型对应的十六进制表达式，避免分隔符、换行与引号破坏脚本。会改变引号或反斜杠解释的 ANSI_QUOTES／NO_BACKSLASH_ESCAPES 模式暂不自动转换；内置连接与导入执行检查会话模式，要求人工处理或使用官方工具，不修改全局参数。
