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
 const names={activity:'执行',browser:'浏览器',delivery:'交付',statistics:'统计',requirements:'需求',settings:'任务配置'};
 if(await panel.evaluate(node=>node.tagName==='DIALOG')){if(await panel.evaluate(node=>node.open))return;if(name)await page.getByRole('tab',{name:names[name],exact:true}).click();await page.getByRole('button',{name:'预览设置',exact:true}).click();return;}
 if(name)await page.getByRole('tab',{name:names[name],exact:true}).click();
 if(name==='settings'){const title=await panel.locator(':scope > summary').textContent();await page.getByRole('navigation',{name:'任务设置分类',exact:true}).getByRole('button',{name:title,exact:true}).click();}
 else {const raw=panel.locator('xpath=ancestor::details[contains(@class,"execution-raw")]');if(await raw.count()&&(!await raw.evaluate(node=>node.open)||!await raw.isVisible())){const tab=page.getByRole('tab',{name:'原始日志与审查',exact:true});if(await tab.count())await tab.click();else await raw.locator(':scope>summary').click();}if(!(await panel.evaluate(node=>node.open)))await panel.locator(':scope > summary').click();}
}
export async function openWorkspaceSection(page,title){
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
 await page.getByRole('tab',{name:'执行',exact:true}).click();await page.getByRole('tab',{name:'原始日志与审查',exact:true}).click();
}
