import {mkdir,writeFile,access} from "node:fs/promises";
import {execFileSync} from "node:child_process";
import path from "node:path";

// Register the actual project check through discovery, as users do in the form.
export async function prepareContentChecks(...projects){
 for(const project of projects){
  await mkdir(path.join(project,"tests"),{recursive:true});
  await writeFile(path.join(project,"tests/delivery.test.cjs"),"const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs');test('delivery',()=>assert.equal(fs.readFileSync('app.txt','utf8'),'delivered'));\n");
  if(await access(path.join(project,".git")).then(()=>true,()=>false)){
  execFileSync("git",["-C",project,"add","tests/delivery.test.cjs"]);
  execFileSync("git",["-C",project,"commit","-m","添加交付内容验证测试"]);
  }
 }
}
export async function selectContentCheck(page,...projects){
 await prepareContentChecks(...projects);
 const options=page.locator("#create-check-options");if(!await options.evaluate(node=>node.open))await options.locator(":scope>summary").click();
 await page.getByRole("button",{name:"扫描已有检查",exact:true}).click();
 await page.getByRole("checkbox",{name:"Node 内置自动化测试",exact:true}).check();
}

// Use the normal disclosure controls when a scenario needs technical overrides.
export async function openAdvancedTaskOptions(page){
 const form=page.locator('#create-dialog');
 for(const selector of ['.role-options','#create-runtime-options','#create-check-options']){
  const details=form.locator(selector);
  if(await details.isVisible()&&!await details.evaluate(node=>node.open))await details.locator(':scope > summary').click();
 }
}

export async function openWorkspacePanel(page,panel){
 const name=await panel.evaluate(node=>node.closest('[data-workspace-pane]')?.dataset.workspacePane);
 const names={activity:'执行',assignments:'派单',browser:'浏览器',delivery:'交付',statistics:'统计',requirements:'需求',settings:'任务配置'};
 if(await panel.evaluate(node=>node.tagName==='DIALOG')){if(await panel.evaluate(node=>node.open))return;if(name)await page.getByRole('tab',{name:names[name],exact:true}).click();await page.getByRole('button',{name:'预览设置',exact:true}).click();return;}
 if(name==='settings'){
  const nested=await panel.evaluate(node=>Boolean(node.parentElement.closest('.task-monitor')));
  await openTaskSetting(page,nested?'监控与恢复':await panel.locator(':scope > summary').textContent());
  if(nested&&!(await panel.evaluate(node=>node.open)))await panel.locator(':scope > summary').click();
  return;
 }
 if(name==='activity'&&await panel.locator('xpath=ancestor::details[contains(@class,"execution-raw")]').count()){
  await openExecutionLogs(page);
 }else if(name)await page.getByRole('tab',{name:names[name],exact:true}).click();
 if(!(await panel.evaluate(node=>node.open)))await panel.locator(':scope > summary').click();
}
export async function openTaskSetting(page,name){
 const menu=page.getByRole('menu',{name:'任务设置分类',exact:true});
 if(!await menu.isVisible())await page.getByRole('tab',{name:'任务配置',exact:true}).click();
 await menu.getByRole('menuitemradio',{name,exact:true}).click();
}
export async function openWorkspaceSection(page,title){
 if(title==='用量与预算'){await openTaskSetting(page,'运行与资源');return;}
 if(title==='派单与审查记录'){await page.getByRole('tab',{name:'派单',exact:true}).click();return;}
 if(title==='交付版本'){await page.getByRole('tab',{name:'交付',exact:true}).click();await page.getByRole('button',{name:'查看版本详情',exact:true}).click();return;}
 if(['开发方案与验收确认','待处理与后续需求'].includes(title)){await page.getByRole('tab',{name:'需求',exact:true}).click();const back=page.getByRole('button',{name:/^返回(需求总览|分析记录)$/});while(await back.isVisible())await back.click();await page.getByRole('navigation',{name:'需求页面',exact:true}).getByRole('button',{name:title,exact:true}).click();return;}
 if(title==='预览设置'){await openWorkspacePanel(page,page.locator('.task-page .preview-panel'));return;}
 const panel=page.locator('.task-page details').filter({has:page.locator('summary').getByText(title,{exact:true})}).last();await openWorkspacePanel(page,panel);
}

export async function openAppSettingsPage(page,name='执行器与模型'){
 const dialog=page.locator('#settings-dialog');
 if(!await dialog.evaluate(node=>node.open))await page.locator('#agent-settings').click();
 await dialog.getByRole('navigation',{name:'应用设置分类',exact:true}).getByRole('button',{name,exact:true}).click();
 return dialog;
}

export async function openExecutionLogs(page){
 await openExecutionView(page,'原始日志与审查');
}

export async function openExecutionView(page,name){
 const trigger=page.getByRole('tab',{name:'执行',exact:true});
 const menu=page.getByRole('menu',{name:'执行记录',exact:true});
 if(!await menu.isVisible())await trigger.click();
 if(await trigger.getAttribute('aria-haspopup')==='menu'){
  await menu.getByRole('menuitemradio',{name,exact:true}).click();
 }else if(name==='原始日志与审查'){
  const raw=page.locator('.execution-raw');
  if(await raw.evaluate(node=>node.tagName==='DETAILS'&&!node.open))await raw.locator(':scope>summary').click();
 }
}
