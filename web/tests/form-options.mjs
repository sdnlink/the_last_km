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
