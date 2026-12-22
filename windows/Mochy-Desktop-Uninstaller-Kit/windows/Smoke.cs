#if TEST
using System;
using System.Threading.Tasks;
using System.IO;
using Microsoft.Web.WebView2.Core;
partial class Host {
    async Task WaitFor(string expr){
        for(int i=0;i<80;i++){
            if(await web.CoreWebView2.ExecuteScriptAsync(expr)=="true")return;
            await Task.Delay(100);
        }
        throw new Exception(expr+" "+await web.CoreWebView2.ExecuteScriptAsync("document.body.innerText"));
    }
    async void Smoke(object sender,CoreWebView2NavigationCompletedEventArgs args){
        string lang=Environment.GetEnvironmentVariable("QA_LANGUAGE");
        string expected=lang=="unknown"?"en":lang=="es"?"es-419":lang;
        string output=Product.Root+"-"+lang;
        try{
            var w=web.CoreWebView2;
            await WaitFor("!!document.querySelector('#purge:not(:checked):enabled')&&!document.querySelector('select')&&document.documentElement.lang=='"+expected+"'&&document.querySelector('video.visible')?.currentTime>0.25");
            await Task.Delay(320);
            string size=await w.ExecuteScriptAsync("[document.body.scrollWidth,document.body.scrollHeight,innerWidth,innerHeight]");
            using(var f=File.Create(output+".png"))await w.CapturePreviewAsync(CoreWebView2CapturePreviewImageFormat.Png,f);
            if(lang=="es"){
                await w.ExecuteScriptAsync("purge.click();uninstall.click()");
                await WaitFor("!!document.querySelector('#confirmPurge')");
                await w.ExecuteScriptAsync("document.querySelector('#back').click()");
                await WaitFor("!!document.querySelector('#purge:not(:checked)')");
                await w.ExecuteScriptAsync("purge.click();uninstall.click()");
                await Task.Delay(350);
                using(var f=File.Create(output+"-confirm.png"))await w.CapturePreviewAsync(CoreWebView2CapturePreviewImageFormat.Png,f);
                await w.ExecuteScriptAsync("confirmPurge.click()");
            }else await w.ExecuteScriptAsync("uninstall.click()");
            await WaitFor("document.querySelector('video.visible')?.src.includes('progress-loop')&&document.querySelector('video.visible').currentTime>0.2&&document.querySelector('#track')?.getAttribute('aria-valuenow')>0");
            using(var f=File.Create(output+"-progress.png"))await w.CapturePreviewAsync(CoreWebView2CapturePreviewImageFormat.Png,f);
            await WaitFor("!!document.querySelector('#close')&&!!document.querySelector('.thanks')&&document.documentElement.lang=='"+expected+"'&&document.querySelector('video.visible')?.src.includes('farewell')&&document.querySelector('video.visible').currentTime>0.25");
            using(var f=File.Create(output+"-finish.png"))await w.CapturePreviewAsync(CoreWebView2CapturePreviewImageFormat.Png,f);
            File.WriteAllText(output+".txt","OK "+size);
        }catch(Exception ex){File.WriteAllText(output+".txt",ex.ToString());}
        Close();
    }
}
#endif
