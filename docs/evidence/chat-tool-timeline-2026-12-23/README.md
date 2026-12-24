# AI 对话工具步骤采用执行时间轴

基线3fe8d75。用户明确要求AI对话的工具步骤也按执行记录的时间轴展示。生产改动限supervision-ui.js的taskChatDialog活动渲染及style.css：移除工具卡片，复用execution-event/execution-command，时间与文字列、字号、状态和展开详情一致；旧steps ol和消息顺序保持，不改后端、去重协议、预算或真实任务。

activities无独立步骤时间，时间列使用所属消息created_at，title/aria明确“对话开始时间”，缺失或非法显示未知且无datetime；不伪造执行发生时间。全文命令及输出纯文本展开，预览160字或多行加省略，退出码0保留，pre可聚焦滚动，Map节点原位更新保持open、焦点及内部位置。空工具区零高度。

chat-final2.log为4项真实Chrome专项（1100/390宽），包括同屏执行行computed style对照、异常时间/状态、重复刷新/跨消息同ID、全文及HTML纯文本、展开焦点/阅读位置、真实wheel/键盘上下与边界交还主feed、暂停更新不抢位置。regression-final.log为最终CSS候选既有16项全部通过，regression.log为上一轮完整16项通过（格式5项＋统一流/聊天11项），冻结测试未修改。chat-test.log及style-debug.log原2通过2失败保留：由独立样式比较发现容器左右内距缺失，后补与执行容器相同20/16px；chat-test2及chat-final均4通过，最终仅增加截图滚到工具区域的准备，不弱化断言。

V8原始样本和js-coverage.json：生产新增改可执行映射行24/24行首测量点命中，无未测行；不是每表达式、分支或全仓覆盖。CSS依据实际样式/几何/交互验证。docs/design/chat-tool-timeline四阶段逐份独立审核，源码注释阶段正文摘要一致。

desktop-build.log完整原生portable构建，未使用Docker、不替换宿主glibc；host-glibc.txt记录宿主。embedded-assets.json确认当前三份JS/CSS的Brotli资产存在于发行core，记录core及单文件run摘要。native-check初版坐标误点新建任务，原日志保留；prepare-native沿独立HTTP入口读取revision后把合成聊天快照放入同版本，仅用于UI测试。native-check2及native-details在隔离Xvfb里操作真实发行launcher/WebKit，截图观察时间列、薄分隔、成功/失败状态及展开输出；wheel前后主区向上移动，Next后输出区有可见焦点框和内部位置变化。截图未量化原生滚动距离或所有边界，Chrome专项承担精确DOM/滚动断言。不是业务执行器、SDK或全量迁移验收。原生环境存在dconf只读、portal/总线警告，保留原文；初版测试任务缺workflow导致恢复提示，补充独立workflow后复测，不改真实用户数据。
