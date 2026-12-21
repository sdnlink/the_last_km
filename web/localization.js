// Reuse the compatibility console's catalog; logs, reports and user input stay original.
import messages from "./translations.js";
const extra={"统计":"Statistics","任务统计":"Task statistics","需求分析":"Requirement analysis","当前阶段：{0}":"Current stage: {0}","取消分析":"Cancel analysis","Reviewer 已完成分析，需求已加入队列。":"Reviewer finished; requirements were queued.","Reviewer 分析未完成。原始需求已保留，可在需求页重试。":"Analysis incomplete. The original request is saved; retry on the Requirements tab.","Reviewer 正在分析，完成后自动加入队列。":"Reviewer is analyzing; requirements will be queued automatically.","分析并加入队列":"Analyze and queue","输入需求，Reviewer 分析后加入队列…":"Enter requirements for Reviewer to analyze and queue…","Reviewer 需求分析":"Reviewer requirement analysis","Reviewer 正在分析":"Reviewer is analyzing","分析完成，已加入队列":"Analyzed and queued","分析未完成":"Analysis incomplete","重试分析":"Retry analysis","Reviewer 分析与原始需求":"Reviewer analysis and original requirements","需求已保存，Reviewer 正在分析。分析完成后自动加入队列。":"Saved. Reviewer is analyzing; requirements will be queued automatically.","高级验收设置":"Advanced acceptance settings","打开目录":"Open folder","选择目录":"Choose folder","选择项目目录":"Choose project folder","目录路径":"Folder path","上一级":"Parent folder","使用此目录":"Use this folder","打开":"Open","待处理与后续需求":"Pending and queued requirements","需求已保存，当前角色结束后交给 Reviewer 拆解。":"Saved; Reviewer will plan after the current role finishes.","需求已保存，当前角色结束后加入队列尾部。":"Saved; it will be appended to the queue after the current role finishes.","已加入队列，执行前由 Reviewer 拆解。":"Queued; Reviewer will plan before execution.","需求已保存，交由 Reviewer 重新拆解。":"Saved for Reviewer to revise the plan.","执行结论":"Conclusions","暂无执行结论":"No conclusions yet","执行过程":"Execution details","执行过程（{0}）":"Execution details ({0})","更新任务需求":"Update task requirements","更新需求":"Update requirements","需求处理方式":"How to apply requirements","临时调整需求":"Adjust current requirements","追加到需求队列尾部":"Append to the requirement queue","补充或调整需求…":"Add or revise requirements…","当前完整需求":"Complete current requirements","刷新需求":"Refresh requirements","需求附件":"Requirement attachments","已加入队列，执行前由 Reviewer 拆解":"Queued; Reviewer will plan before execution","需求已保存，交由 Reviewer 重新拆解":"Saved for Reviewer to revise the plan","调整任务侧栏宽度":"Resize task sidebar","具体情况":"Details","结论":"Conclusion","等待条件":"Waiting for","未解决的问题":"Open issues","下一步要求":"Next actions","后续处理":"What happens next","验收结果":"Acceptance result","代码状态":"Code status","技术详情":"Technical details","执行记录":"Execution activity","当前执行情况":"Current execution","执行阶段":"Execution stages","原始日志与审查":"Raw logs and reviews","运行后在这里查看执行记录":"Run the task to view its activity","应用设置":"Application settings","配置应用默认值":"Configure application defaults","任务设置":"Task settings","应用设置分类":"Application settings categories","任务设置分类":"Task settings categories","执行器与模型":"Agents and models","界面与导入":"Appearance and import","日志与清理":"Logs and cleanup","关闭设置":"Close settings","运行与资源":"Runtime and resources","用量与预算":"Usage and budgets","暂停并保存角色":"Pause and save roles","执行现场":"Execution activity","实时运行":"Live","正在运行":"Running","任务执行看板":"Task execution dashboard","任务动态":"Task activity","当前派单":"Current assignment","累计时长":"Elapsed time","已接收交付":"Accepted deliveries","等待启动当前任务":"Waiting to start task","需求规划":"Requirements planning","需求覆盖复核":"Coverage review","实施与验证":"Implementation and verification","异常仲裁":"Recovery arbitration","交付完成":"Delivery complete","正在执行命令":"Executing command","等待执行":"Waiting to run","执行受阻":"Execution blocked","进行中":"In progress","等待":"Waiting","已停留":"Inactive","主题":"Theme","布局":"Layout","语言":"Language","历史任务":"Legacy tasks","清理日志":"Clean logs","Paseo 后端":"Paseo backend","附加仓库":"Additional repositories","仓库绑定":"Repository bindings","预览仓库":"Preview repository","交付版本":"Delivery versions","新建任务":"New task","加入后续队列":"Queue requirements","需求":"Requirements","任务类型":"Task type","执行器":"Agents","需求与执行配置":"Requirements and execution","交付类型":"Delivery type","代码":"Code","文档":"Documentation","服务":"Service","部署":"Deployment","其他":"Other","AI 开发任务":"AI development task","命令任务":"Command task","新建开发任务":"New development task","新建命令任务":"New command task","累计运行时间上限（分钟）":"Total runtime limit (minutes)","累计模型调用上限":"Total model call limit","项目存储上限（MB）":"Project storage limit (MB)","项目绝对路径":"Absolute project path","执行器绝对路径":"Absolute agent executable","模型":"Model","推理强度":"Reasoning effort","默认":"Default","每个派单验收交付后立即提交并合入 main":"Commit and merge into main after each accepted delivery","派单与审查记录":"Assignments and reviews","角色配置":"Role configuration","保存角色":"Save roles","启动预览":"Start preview","停止预览":"Stop preview","打开预览":"Open preview","项目内静态页面目录":"Static page directory in project","资源使用":"Resource usage","导入旧任务":"Import legacy task","旧版任务记录":"Legacy task records","旧任务运行目录":"Legacy run directory","配置原生续接任务":"Configure native continuation","清理空闲编译缓存":"Clean idle build caches","更新运行上限":"Update limits","调整检查":"Update checks","激活已验收程序":"Activate accepted executable","回滚已激活程序":"Roll back executable","已验收程序绝对路径":"Accepted executable path","安装目标绝对路径":"Installation destination","当前交付后执行的需求":"Requirements after the current delivery","补充或调整的需求":"Additional or revised requirements","图片或文档":"Images or documents","执行器类型":"Agent type","检查配置（编号与命令的 JSON 对象）":"Checks (JSON object of IDs and commands)","累计用量":"Total usage","已验收交付":"Accepted deliveries"};
const catalog={...messages,...extra,
 "监控与恢复":"Monitoring and recovery","定时巡检":"Scheduled inspection","本地配置自动恢复":"Restore local configuration",
 "本地配置自动恢复已启用":"Local configuration recovery enabled","本地配置自动恢复已关闭":"Local configuration recovery disabled",
 "任务失败时自动生成 AI 建议":"Automatically generate AI advice on failure","当前异常":"Current failure",
 "生成 AI 建议":"Generate AI advice","重新生成 AI 建议":"Retry AI diagnosis","打开报告修正":"Open report correction",
 "Reviewer 正在诊断":"Reviewer is diagnosing the failure","AI 修正建议":"AI repair guidance","查看依据与原始日志":"View evidence and original logs",
 "当前条目":"Current item",
 "派单":"Assignments","开发派单":"Development assignments","需求详设":"Requirement design","详情":"Details","任务单详情":"Assignment details","关闭详情":"Close details","查看 {0} 详情":"View {0} details",
 "搜索编号或摘要":"Search by ID or summary","搜索派单或详设":"Search assignments or designs","记录类型":"Record type","记录状态":"Record status","没有匹配的记录":"No matching records","显示 {0} / {1} 条记录":"Showing {0} / {1} records",
 "当前派单":"Current assignment","待详设":"Design pending","已提交详设":"Design submitted","详设已通过":"Design approved","尚未登记逐条需求":"No detailed requirements yet","尚未生成派单，当前仍在规划需求":"Planning requirements. No assignments yet.","刷新派单记录":"Refresh assignments",
 "名称或 task 编号":"Name or task ID","筛选任务状态":"Filter task status","需要处理":"Needs attention","没有匹配的任务":"No matching tasks",
 "查看错误与修正":"View error and correct report","错误与修正指导":"Error and correction guidance","查看本轮 JSON 模板":"View this turn's JSON template","查看原始报告":"View original report","控制器未返回错误详情":"The controller returned no error details",
 "输入需求":"Input requirement","预期输出":"Expected output","实现方案":"Implementation design","验证方式":"Verification method","当前结论":"Current conclusion","前置需求":"Prerequisites","前置派单":"Prerequisite assignments",
 "需求页面":"Requirement pages","返回需求总览":"Back to requirements overview","返回分析记录":"Back to analysis records","需求分析详情":"Requirement analysis details","暂无需求分析记录":"No requirement analysis records",
 "交付任务列表":"Delivery task list","查看全部任务列表":"View all tasks","查看已交付任务列表":"View delivered tasks","查看待补验任务列表":"View tasks needing verification","查看待交付任务列表":"View pending deliveries",
 "返回交付列表":"Back to deliveries","查看审计详情":"View audit details","查看版本详情":"View version details","刷新交付版本":"Refresh delivery versions","正在读取交付版本":"Reading delivery versions","审计引用详情":"Audit reference details","交付版本详情":"Delivery version details",
 "已验收 {0} 项任务，审查结论与证据引用保留在详情中。":"{0} tasks accepted. Review conclusions and evidence references are available in details.",
 "{0} 个交付提交，版本绑定与完整记录可在详情中查看。":"{0} delivery commits. Version bindings and complete records are available in details.",
 "界面设计":"Interface design","新建界面设计任务":"New interface design task","设计简述":"Design brief","目标用户":"Target users","使用场景":"Use cases","设备与分辨率":"Devices and viewport sizes","品牌风格":"Brand style","设计图纸":"Design drawings","图纸或说明":"Drawing or specification","选择产物":"Select artifact","待签收设计交付":"Design delivery pending acceptance","选择设计方案":"Choose a design option","请选择方案":"Select an option","确认设计方案并继续":"Approve design option and continue","签收图纸并交付":"Accept and deliver drawings","请先选择设计方案":"Choose a design option first","签收图纸后写回设计目录":"Publish to the design folder after approval","项目版本记录":"Project versions","恢复为独立工作副本":"Restore as a separate worktree","暂无已验收版本":"No accepted versions yet",
 "应用并继续开发":"Apply and resume development",
 "输入或粘贴补充需求":"Enter or paste additional requirements",
 "补充需求已保存。":"Additional requirements saved.",
 "需求已保存，恢复后先处理已保留的报告。":"Requirements saved. The existing report will be processed first.",
 "需求已应用，已请求 Reviewer 重新规划。":"Requirements applied. Reviewer has been asked to revise the plan.",
};
Object.assign(catalog,{
 "业务需求与预期结果":"Business requirements and expected results",
 "查看需求来源":"View requirement sources",
 "尚未冻结业务需求":"Business requirements have not been frozen",
 "已配置 API 接入（通过 CLI 执行）":"API configured (executed through CLI)",
 "使用本机 CLI 登录与配置":"Use local CLI login and configuration",
 "通过 MCP 接入":"Connected through MCP",
 "改用 CLI":"Use CLI",
 "改用应用 API":"Use application API",
 "任务操作":"Task actions",
 "需求摘要":"Requirements excerpt",
 "当前需求":"Current requirements",
 "处理与记录":"Workflow and history",
 "查看完整补充":"Read full update",
 "需求总览":"Requirements overview",
 "需求处理数量":"Requirement processing counts",
 "待处理补充":"Pending updates",
 "后续排队":"Queued next",
 "分析记录":"Analysis records",
 "查看完整需求":"Read full requirements",
 "完整需求与附件":"Full requirements and attachments",
 "待应用补充":"Updates to apply",
 "后续需求队列":"Requirement queue",
 "暂无后续需求":"No queued requirements",
 "需求分析记录":"Requirement analysis history",
 "等待补充决定或执行环境":"Awaiting decisions or execution environment",
 "执行方案待确认":"Execution plan awaiting confirmation",
 "正在处理当前需求":"Processing the current requirements",
 "可补充或调整需求":"Requirements can be added or revised",
 "排队 {0}":"Queue {0}",

 "展开输入":"Expand input",
 "收起输入":"Collapse input",
 "交付总览":"Delivery overview",
 "全部任务":"All tasks",
 "已交付":"Delivered",
 "待交付":"Awaiting delivery",
 "搜索任务或交付内容":"Search assignments or deliveries",
 "搜索交付任务":"Search deliveries",
 "筛选交付状态":"Filter delivery status",
 "全部状态":"All statuses",
 "代码交付位置":"Code publication location",
 "任务交付":"Task delivery",
 "独立验证":"Independent verification",
 "交付结果":"Delivered result",
 "计划交付":"Planned delivery",
 "交付产物":"Delivery artifacts",
 "尚未交付":"Not delivered",
 "任务详情":"Assignment details",
 "阶段说明":"Progress details",
 "未记录交付说明":"No delivery description recorded",
 "交付读取失败，可重新刷新":"Could not load deliveries. Refresh to retry.",
 "没有匹配的交付任务":"No matching delivery assignments",
 "正在读取交付":"Loading deliveries",
 "显示 {0} / {1} 项任务":"Showing {0} / {1} assignments",
 "交付任务 {0}":"Delivery assignment {0}",
 "另有 {0} 项产物，见任务详情":"{0} more artifacts in assignment details",

 "查看待补充事项":"View required input",
 "待补充事项":"Required input",
 "填写决定与环境":"Enter decisions and environment",
 "填写业务决定、可观察预期和可用执行环境":"Enter decisions, observable expectations and available execution environment",
 "当前任务通过补充需求确认业务决定，尚无待确认的执行方案。":"Submit business decisions through the requirements input. No execution plan is awaiting confirmation.",
 "每个派单验收交付后合入 main":"Merge into main after each accepted delivery",

 "打开项目预览":"Open project preview","阻塞原因":"Blocker", "查看原始日志":"View raw logs", "请查看原始日志中的错误输出":"Check the error output in the raw logs",
 "任务配置":"Task configuration","执行记录":"Execution history","跟随最新":"Follow latest","执行结论：跟随最新":"Conclusions: follow latest","执行过程：跟随最新":"Process: follow latest","原始日志与审查：跟随最新":"Raw logs and reviews: follow latest",
 "任务工作区":"Task workspace","执行":"Execution","浏览器":"Browser","交付":"Delivery","设置":"Settings","任务浏览器":"Task browser","打开浏览器":"Open browser","刷新页面":"Reload page","返回项目首页":"Project home","停止浏览器":"Stop browser","浏览器输入":"Browser input","输入文本":"Insert text","浏览器连接中断":"Browser disconnected","浏览器未启动":"Browser stopped","浏览器运行中":"Browser running","当前项目预览":"Current project preview","启动项目预览后打开浏览器":"Start the project preview to open the browser","未发现 Chrome 或 Edge":"Chrome or Edge not found","清理归档":"Clean archive","执行归档清理":"Delete archived task","清理归档：{0}":"Clean archive: {0}",

 "系统 CPU {0}":"System CPU {0}","进程树 CPU {0}":"Process tree CPU {0}","进程树内存 {0}":"Process tree memory {0}","磁盘可用 {0}":"Available disk {0}",
 "日志保留策略":"Log retention policy","日志保留与清理":"Log retention and cleanup","自动清理旧日志":"Automatically prune old logs","沿用全局保留策略":"Use global retention policy","保留最近轮次（0 为全部）":"Recent turns to retain (0 for all)","日志至少保留天数":"Minimum log age in days","单个聚合日志上限（MB，0 为不限）":"Aggregate log limit (MB, 0 for unlimited)","保留最近完成的归档任务":"Recent completed archives to retain","完成归档至少保留天数":"Minimum completed archive age in days","保留最近审计归档副本":"Recent audit bundles to retain","审计归档至少保留天数":"Minimum audit bundle age in days","读取保留策略":"Load retention policy","保存保留策略":"Save retention policy","预览日志清理":"Preview log cleanup","执行日志清理":"Apply log cleanup","下载保留日志":"Download retained log","检查点、交付证据和未知文件保留":"Checkpoints, delivery evidence and unknown files are retained","保留策略已保存，聚合日志上限从下次执行生效":"Retention policy saved; aggregate limits apply on the next attempt","等待采样":"Awaiting sample","运行进程树":"Running process tree","父进程":"Parent process","程序":"Program","内存":"Memory","清理":"Prune","保留":"Retain","可清理 {0} 个文件 · {1} MB":"Prunable: {0} files · {1} MB","已清理 {0} 个文件 · {1} MB · ":"Pruned {0} files · {1} MB · ",

  "当前分支":"Current branch","当前分支包含此提交":"Commit present in current branch",
  "历史交付":"Historical delivery","已校验历史结论":"Verified historical conclusion","引用正常":"Reference available","引用已变化":"Reference changed","引用缺失":"Reference missing","旧交付未保存 Git 结论":"No Git conclusion was saved for this older delivery","已校验":"Verified","待执行":"Pending","尚未生成派单":"No assignments yet","此模块没有派单":"No assignments in this module","完整结论与版本绑定":"Full conclusions and version bindings","仓库":"Repository","原分支":"Source branch","提交":"Commit","候选树":"Candidate tree","作者":"Author","提交说明":"Commit subject","原分支包含此提交":"Commit present in source branch","提交时间":"Commit time","检查与证据":"Checks and evidence","历史提交":"Historical commit","没有摘要":"No summary","尚无审计引用":"No audit references","无需处理":"No action needed","可执行":"Ready to apply","查看提交 {0}":"View commit {0}","已处理 {0} 个仓库":"Processed {0} repositories","正在读取提交":"Reading commit","差异超过显示上限，仅显示已读取部分":"Diff exceeds the display limit; only the captured portion is shown","是":"Yes","否":"No",
  "业务交付":"Business delivery","刷新业务进度":"Refresh business progress","筛选业务模块":"Filter business module","全部模块":"All modules","查看提交":"View commit","Git 交付详情":"Git delivery details","关闭提交详情":"Close commit details","审查结论":"Review conclusions","变更文件":"Changed files","提交差异":"Commit diff","审计引用":"Audit references","预览操作":"Preview operation","执行操作":"Apply operation","审计操作":"Audit operation","操作":"Operation","查看引用":"List references","迁移旧审计分支":"Migrate audit branches","归档审计引用":"Archive audit references","恢复审计引用":"Restore audit references",
  "角色执行参数":"Role execution settings","单轮时限（秒，0 为不限）":"Turn limit (seconds, 0 for unlimited)","空闲时限（秒，0 为不限）":"Idle limit (seconds, 0 for unlimited)","网络重试时限（秒，0 为不限）":"Network retry limit (seconds, 0 for unlimited)","传输失败重试间隔（秒）":"Transport retry delay (seconds)","单轮输出上限（MB）":"Turn output limit (MB)","保存执行参数":"Save execution settings","环境诊断":"Environment diagnostics","检查运行环境":"Inspect environment","尚未验证":"Not verified",

  "接口类型":"Interface type","清除已保存密钥":"Clear saved key","已保存，留空保留":"Saved; leave blank to retain","重新读取":"Reload settings","检测完成":"Version check completed","配置已保存，请重新读取":"Settings saved; reload to continue","配置 {0}":"Configure {0}",

  "查看归档":"View archives","归档任务":"Archived tasks","清空归档任务":"Delete all archived tasks","删除任务":"Delete task","任务管理":"Task management","修正角色报告":"Correct role report","读取当前报告":"Load current report","修正后的角色报告（JSON）":"Corrected role report (JSON)","保存修正":"Save correction","保存并续审":"Save and resume review","没有待修正的角色报告":"No captured report to correct","请先暂停或停止任务，再修正角色报告":"Pause or stop before correcting a report","暂无归档任务":"No archived tasks","时间未记录":"Time not recorded","检查点与交付证据":"Checkpoint and delivery evidence","日志模块":"Log module","日志尝试编号":"Log attempt","日志流":"Log stream","读取归档日志":"Read archived log","继续读取日志":"Read more log","上一页":"Previous page","下一页":"Next page",

  "保存后暂停":"Pause after saving","待处理追加需求":"Pending requirement updates","需求已保存，正在暂停":"Requirements saved; pausing","已保存，等待当前角色报告接收":"Saved; waiting for the current role report","需求已保存":"Requirements saved","待加入后续队列：":"Pending queue: ","待应用：":"Pending: ",
  "日志仅保留最近 1 MiB":"Logs retain only the latest 1 MiB",
  "需求基线检查":"Acceptance baseline checks","客观检查":"Automated checks","问题回应":"Issue responses","争议裁决":"Dispute arbitration",
  "开发任务类型":"Development type","新功能":"New feature","Bug 修复":"Bug fix","重构":"Refactor","Worker 拆解":"Worker planning",
  "待发送附件":"Attachments to send","查看图片 {0}":"View image {0}","移除附件 {0}":"Remove attachment {0}","图片预览":"Image preview","无法预览此图片":"This image could not be previewed","删除图片":"Delete image","关闭预览":"Close preview",
  "项目预览":"Project preview","预览类型":"Preview type","自动识别":"Detect automatically","静态页面":"Static files","Vite 开发服务":"Vite development server","项目内预览目录":"Project-relative preview directory","测试后端地址（可选）":"Test backend URL (optional)","尚未读取预览状态":"Preview status not loaded","刷新预览":"Refresh preview","预览日志":"Preview logs","尚未启动":"Not started","预览启动中":"Preview starting","预览已就绪":"Preview ready","需要测试后端地址":"Test backend URL required","预览启动失败":"Preview failed","预览已中断":"Preview interrupted",
  "进程与共享存储上限":"Process and shared storage limits","单进程内存上限（MB，0 为不限）":"Per-process memory limit (MB, 0 for unlimited)","单文件上限（MB，0 为不限）":"File size limit (MB, 0 for unlimited)","Git 历史上限（MB，0 为不限）":"Git history limit (MB, 0 for unlimited)","本机会话库上限（MB，0 为不限）":"Shared agent storage limit (MB, 0 for unlimited)","共享编译缓存上限（MB，0 为不限）":"Shared build cache limit (MB, 0 for unlimited)","资源配额":"Resource quotas","刷新资源统计":"Refresh storage usage","Git 历史":"Git history","本机会话库":"Shared agent storage","共享编译缓存":"Shared build caches","共享目录":"Shared directories","尚未统计":"Not measured","{0} MB（统计不完整）":"{0} MB (incomplete scan)",
  "累计 Token 上限（0 为不限）":"Total token limit (0 for unlimited)","累计费用上限（美元，0 为不限）":"Total cost limit (USD, 0 for unlimited)","模型用量":"Model usage","已报告 Token":"Reported tokens","已报告费用（美元）":"Reported cost (USD)","未采集":"Unavailable","未报告（{0} 次）":"Unreported ({0} calls)","{0}（另有 {1} 次未报告）":"{0} ({1} additional calls unreported)",
  "任务巡检":"Task supervision","全局巡检":"Global supervision","定时巡检（可选）":"Scheduled supervision (optional)","启用任务巡检":"Enable task supervision","巡检频率（Cron）":"Supervision cadence (Cron)","执行器 / 模型":"Provider / model","保存日程":"Save schedule","刷新日程":"Refresh schedule","暂停巡检":"Pause supervision","恢复巡检":"Resume supervision","尚未读取日程":"Schedule not loaded","尚未启用":"Not configured","巡检已启用":"Supervision active","巡检已暂停":"Supervision paused","日程已到期":"Schedule expired","日程已结束":"Schedule completed","巡检服务不可用":"Supervision service unavailable","日程操作未完成，请刷新核对":"Schedule operation incomplete; refresh to reconcile","下次巡检 {0}":"Next supervision: {0}",
  "扫描已有检查":"Scan existing checks","预检所选检查":"Preflight selected checks","检查依赖预检结果":"Check prerequisites","CI 检查来源":"CI check sources","正在扫描":"Scanning","正在预检运行前提":"Checking prerequisites","未发现已有检查入口":"No existing check entry points found","请先填写项目绝对路径":"Enter the absolute project path first","发现 {0} 项检查":"Found {0} checks","运行前提已具备，尚未执行检查":"Prerequisites ready; checks have not run","缺少运行前提，可由 Worker 准备环境":"Prerequisites missing; Worker can prepare them","运行前提已具备":"Prerequisites ready",
  "模块与逐条需求验收":"Modules and requirement acceptance","已登记检查":"Registered checks","业务模块":"Business modules","逐条需求":"Individual requirements","添加业务模块":"Add business module","添加需求验收项":"Add requirement","模块编号":"Module ID","模块验收标准（每行一项）":"Module acceptance criteria (one per line)","依赖模块编号（逗号分隔）":"Prerequisite module IDs (comma separated)","检查编号（逗号分隔）":"Check IDs (comma separated)","模块文件范围（每行一项）":"Module file scope (one per line)","需求编号":"Requirement ID","需求验收内容":"Requirement acceptance","关联模块编号（逗号分隔）":"Related module IDs (comma separated)","证据文件路径（每行一项）":"Evidence file paths (one per line)","移除业务模块":"Remove business module","移除需求验收项":"Remove requirement","已验收":"Accepted","待验收":"Pending acceptance","本地工作区":"Local workspace",
  "切换深色主题":"Switch to dark theme","切换浅色主题":"Switch to light theme","搜索任务":"Search tasks","工作区":"Workspace","模型调用":"Model calls","运行时长":"Runtime","后续需求":"Queued requirements","交付流程":"Delivery workflow","规划":"Planning","覆盖审核":"Coverage","实现":"Implementation","独立审查":"Review",
  "暂停自动恢复":"Pause automatic recovery","停止自动恢复":"Stop automatic recovery","下次探测 {0}":"Next probe: {0}",
  "持续跟踪与恢复":"Continuous recovery","等待目标配置时，从主项目根目录的已提交模板生成文件。目标须被 Git 忽略。":"Restore a missing local configuration from a committed template in the main project root. Git must ignore the destination.","模板文件":"Template file","目标配置":"Destination file","保存并启用":"Save and enable","关闭自动修复":"Disable automatic repair","自动修复已启用":"Automatic repair enabled","自动修复已关闭":"Automatic repair disabled","配置已补齐 · {0}":"Configuration restored · {0}","正在恢复配置 · {0}":"Restoring configuration · {0}","配置恢复失败 · {0}":"Configuration recovery failed · {0}",
  "{0} 个任务":"Tasks: {0}","{0} 个运行中":"Running: {0}","{0} 项已验收交付":"Accepted deliveries: {0}",
  "{0} 个任务 · {1} 个运行中 · {2} 项已验收交付":"Tasks: {0} · Running: {1} · Accepted deliveries: {2}",
  "{0} 次调用 · {1} 秒":"Calls: {0} · {1} s","{0} 次 · {1} 秒":"{0} calls · {1} s",
  "{0} 次调用":"Calls: {0}","{0} 秒":"{0} s","第 {0} 次":"Attempt {0}",
  "进程内存 {0}":"Process memory {0}","执行数据 {0}":"Execution data {0}","系统可用内存 {0}":"Available system memory {0}",
  "Reviewer 规划":"Reviewer planning","独立覆盖审核":"Independent coverage review","Worker 执行":"Worker execution","Reviewer 审查":"Reviewer review","Referee 仲裁":"Referee arbitration","等待恢复条件":"Waiting for recovery conditions","派单已接收":"Assignments accepted",
  "Worker 执行 {0}":"Worker execution {0}","Reviewer 审查 {0}":"Reviewer review {0}","Referee 仲裁 {0}":"Referee arbitration {0}",
  "已完成独立验收":"Independent acceptance completed","审查已接收，尚有检查缺口":"Review accepted; checks remain","已可用":"Ready","待补验":"Needs verification","已合入原分支":"Merged into source branch","已提交":"Committed",
  "附加仓库须填写唯一的名称=绝对路径，main 为主仓库":"Additional repositories require unique name=absolute-path entries; main is the primary repository",
  "派单指定了未登记仓库：{0}":"Assignment references an unregistered repository: {0}",
  "任务预算":"Task budget","程序安装与回滚":"Installation and rollback","运行日志":"Run logs","完成归档":"Completed task archives","审计归档":"Audit archives","角色未记录":"Role unavailable",
  "安装任务":"Installation","等待安装":"Installation queued","正在准备安装":"Preparing installation","正在安装":"Installing","安装已就绪":"Installation ready","读取安装进度失败：{0}":"Could not read installation progress: {0}",
});
const escape=(value)=>value.replace(/[.*+?^${}()|[\]\\]/g,"\\$&");
const patterns=Object.entries(catalog).filter(([key])=>/\{\d+\}/.test(key)).map(([source,target])=>{
  let expression="",end=0;const seen=new Set();
  for(const slot of source.matchAll(/\{(\d+)\}/g)){
    expression+=escape(source.slice(end,slot.index));expression+=seen.has(slot[1])?`\\k<v${slot[1]}>`:`(?<v${slot[1]}>[\\s\\S]*?)`;seen.add(slot[1]);end=slot.index+slot[0].length;
  }
  expression+=escape(source.slice(end));return {expression:new RegExp(`^${expression}$`,"u"),target,prefix:source.slice(0,source.indexOf("{")),specificity:source.replace(/\{\d+\}/g,"").length};
}).sort((a,b)=>b.specificity-a.specificity);
const translatedCache=new Map();
function translateMessage(text){
  if(!text.trim()||text.length>4096)return text;
  const key=text.trim();if(translatedCache.has(key))return text.replace(key,()=>translatedCache.get(key));
  let value=catalog[key];
  if(value==null&&key.includes(" · "))value=key.split(" · ").map(translateMessage).join(" · ");
  if(value==null&&/\p{Script=Han}/u.test(key)){for(const pattern of patterns){if(pattern.prefix&&!key.startsWith(pattern.prefix))continue;const match=pattern.expression.exec(key);if(match){value=pattern.target.replace(/\{(\d+)\}/g,(_,index)=>{const captured=match.groups[`v${index}`];return catalog[captured]??captured;});break;}}}
  if(value==null&&key.startsWith("Error: "))value=`Error: ${translateMessage(key.slice(7))}`;
  value??=key;
  if(translatedCache.size>=2048)translatedCache.delete(translatedCache.keys().next().value);
  translatedCache.set(key,value);return text.replace(key,()=>value);
}
const excluded=".log-output,.workflow-detail,.task-heading,.task-button,.module-title,[data-user-content],textarea,script,style";
export function initializeLocalization(){
  const select=document.querySelector("#language-select");const originals=new WeakMap();const attributes=new WeakMap();
  let language="zh-CN";try{language=localStorage.getItem("auto-monitor.locale")==="en"?"en":"zh-CN";}catch{}
  const translate=(text)=>language==="en"?translateMessage(text):text;
  function update(){
    document.documentElement.lang=language;select.value=language;
    const walker=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT);
    while(walker.nextNode()){
      const node=walker.currentNode;if(node.parentElement?.closest(excluded))continue;
      const prior=originals.get(node);const source=prior&&node.data===prior.rendered?prior.source:node.data;
      const rendered=translate(source);originals.set(node,{source,rendered});if(node.data!==rendered)node.data=rendered;
    }
    for(const node of document.querySelectorAll("[aria-label],[title],[placeholder]")){
      if(node.closest(excluded))continue;let saved=attributes.get(node);if(!saved){saved={};attributes.set(node,saved);}
      for(const name of ["aria-label","title","placeholder"]){if(!node.hasAttribute(name))continue;const value=node.getAttribute(name),prior=saved[name];const source=prior&&value===prior.rendered?prior.source:value;const rendered=translate(source);saved[name]={source,rendered};if(value!==rendered)node.setAttribute(name,rendered);}
    }
  }
  let queued=false;new MutationObserver((records)=>{
    if(records.every((record)=>(record.target.nodeType===Node.ELEMENT_NODE?record.target:record.target.parentElement)?.closest(excluded)))return;
    if(!queued){queued=true;requestAnimationFrame(()=>{queued=false;update();});}
  }).observe(document.body,{subtree:true,childList:true,characterData:true,attributes:true,attributeFilter:["aria-label","title","placeholder"]});
  select.addEventListener("change",()=>{language=select.value;try{localStorage.setItem("auto-monitor.locale",language);}catch{}update();});update();
}
