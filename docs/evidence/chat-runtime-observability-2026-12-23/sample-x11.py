import pathlib,time,json,os
hz=os.sysconf('SC_CLK_TCK')
def sample():
 result={}
 for folder in pathlib.Path('/proc').iterdir():
  if not folder.name.isdigit():continue
  try:
   s=(folder/'stat').read_text();start=s.index('(');end=s.rindex(')');name=s[start+1:end];fields=s[end+2:].split()
   if any(t in name.lower() for t in ['xorg','xvfb','webkit','auto-monitor','ld-linux']):result[folder.name]=(name,int(fields[11])+int(fields[12]))
  except (OSError,ValueError,IndexError):pass
 return result
first=sample();started=time.monotonic();time.sleep(10);second=sample();elapsed=time.monotonic()-started
print(json.dumps({'sampled_at':time.strftime('%Y-%m-%dT%H:%M:%S%z'),'seconds':elapsed,'processes':[{'pid':pid,'name':name,'command':(pathlib.Path('/proc')/pid/'cmdline').read_bytes().replace(b'\0',b' ').decode(errors='replace')[:800],'cpu_percent':round((ticks-first[pid][1])/hz/elapsed*100,2)} for pid,(name,ticks) in second.items() if pid in first]},ensure_ascii=False,indent=2))
