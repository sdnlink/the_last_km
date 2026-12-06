// Use the normal disclosure controls when a scenario needs technical overrides.
export async function openAdvancedTaskOptions(page){
 const form=page.locator('#create-dialog');
 for(const selector of ['.role-options','#create-runtime-options']){
  const details=form.locator(selector);
  if(await details.isVisible()&&!await details.evaluate(node=>node.open))await details.locator(':scope > summary').click();
 }
}
