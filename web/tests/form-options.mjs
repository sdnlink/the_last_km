import {mkdir,writeFile} from "node:fs/promises";
import {execFileSync} from "node:child_process";
import path from "node:path";

// Register the actual project check through discovery, as users do in the form.
export async function selectContentCheck(page,...projects){
 for(const project of projects){
  await mkdir(path.join(project,"tests"),{recursive:true});
  await writeFile(path.join(project,"tests/delivery.test.cjs"),"const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs');test('delivery',()=>assert.equal(fs.readFileSync('app.txt','utf8'),'delivered'));\n");
  execFileSync("git",["-C",project,"add","tests/delivery.test.cjs"]);
  execFileSync("git",["-C",project,"commit","-m","添加交付内容验证测试"]);
 }
 await page.getByRole("button",{name:"扫描已有检查",exact:true}).click();
 await page.getByRole("checkbox",{name:"Node 内置自动化测试",exact:true}).check();
}

// Use the normal disclosure controls when a scenario needs technical overrides.
export async function openAdvancedTaskOptions(page){
 const form=page.locator('#create-dialog');
 for(const selector of ['.role-options','#create-runtime-options']){
  const details=form.locator(selector);
  if(await details.isVisible()&&!await details.evaluate(node=>node.open))await details.locator(':scope > summary').click();
 }
}

export async function openWorkspacePanel(page,panel){
 const name=await panel.evaluate(node=>node.closest('[data-workspace-pane]')?.dataset.workspacePane);
 const names={activity:'执行',browser:'浏览器',delivery:'交付',requirements:'需求',settings:'设置'};
 if(name)await page.getByRole('tab',{name:names[name],exact:true}).click();
 if(!(await panel.evaluate(node=>node.open)))await panel.locator(':scope > summary').click();
}
export async function openWorkspaceSection(page,title){
 const panel=page.locator('details').filter({has:page.locator('summary').getByText(title,{exact:true})}).first();await openWorkspacePanel(page,panel);
}
