import os,zipfile
os.makedirs('zips',exist_ok=True)
base={'12':open('fixtures/scorm12/finish-on-close/imsmanifest.xml',encoding='utf-8').read(),'2004':open('fixtures/scorm2004/multi-sco/imsmanifest.xml',encoding='utf-8').read()}
def page(v,kind):
    api,i,s,t=('API','LMSInitialize','LMSSetValue','LMSFinish') if v=='12' else ('API_1484_11','Initialize','SetValue','Terminate')
    end=f"A.{t}('');"; on=lambda js:f"window.addEventListener('pagehide',function(){{{js}}});"
    st="cmi.core.lesson_status" if v=='12' else "cmi.completion_status"
    js=f"A.{i}('');A.{s}('{st}','incomplete');"
    js={'never':js,'onclose':js+on(end),'clean':js+end,'refused':js+f"A.{t}('x');",'badinit':f"A.{i}('x');",'silent':'',
        'slow':js+on("var e=Date.now()+6000;while(Date.now()<e);"+end)}[kind]
    return f"<html><body><h1>{kind}</h1><script>var w=window;while(!w.{api}&&w.parent!==w)w=w.parent;var A=w.{api};{js}</script></body></html>"
C=[('never',a) for a in ('wait','Terminate','Terminate-Relaunch','Terminate-Reset','Reset-Relaunch','Relaunch','lesson2-Terminate','Force@kill')]+[(k,a) for k in ('onclose','clean') for a in ('Terminate','Reset')]+[('refused','Terminate'),('badinit','Terminate'),('silent','Terminate')]
for v in ('12','2004'):
    for k,a in C+([('slow','Terminate')] if v=='12' else []):
        n=('lesson1.html','lesson2.html') if v=='12' else ('sco1.html','sco2.html','sco3.html')
        with zipfile.ZipFile(f'zips/case-{v}-{k}-{a}.zip','w') as z:
            z.writestr('imsmanifest.xml',base[v]); z.writestr(n[0],page(v,k))
            for x in n[1:]: z.writestr(x,page(v,'clean'))
