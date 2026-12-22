using System;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Web.WebView2.Core;
using System.Windows.Forms;
partial class Host {
    Removal engine=new Removal();
    bool ready,armed;
    async void Message(object sender,CoreWebView2WebMessageReceivedEventArgs args){
        if(args.Source!=Page)return;
        int id=0;
        try{
            dynamic req=json.DeserializeObject(args.WebMessageAsJson);
            id=(int)req["id"];string method=req["method"];
            var data=req["data"];object result=null;
            switch(method){
                case "context":
                    if(busy||engine.Commit)throw new InvalidOperationException();
                    bool installed=engine.Registered(),running=engine.Running();
                    ready=installed&&!running;armed=false;
                    result=new {locale=engine.Language,installed,appRunning=running,canPurge=engine.CanPurge()};break;
                case "review":
                    armed=ready&&!busy&&engine.CanPurge();break;
                case "back":armed=false;break;
                case "remove":
                    bool purge=data["removeAppData"];
                    string op=data["operationId"];
                    if(!ready||busy||purge!=armed||op.Length>80)throw new InvalidOperationException();
                    ready=armed=false;
                    engine.Operation=op;engine.Cancel=false;
                    engine.Progress=(phase,percent,cancellable)=>BeginInvoke(new Action(()=>Send(new {progress=new {operationId=op,phase,percent,cancellable}})));
                    busy=true;
                    try{
                        var completion=new TaskCompletionSource<object>();
                        var worker=new Thread(()=>{
                            try{completion.SetResult(engine.Run(purge));}
                            catch(Exception e){completion.SetException(e);}
                        });
                        worker.SetApartmentState(ApartmentState.STA);worker.Start();
                        result=await completion.Task;
                        // Keep the final validated milestone visible for the video crossfade.
                        if(engine.Commit)await Task.Delay(950);
                        if(engine.Cancel&&!engine.Commit)ready=true;
                    }finally{busy=false;}
                    break;
                case "cancel":if(busy&&engine.Operation==data["operationId"]&&!engine.Commit)engine.Cancel=true;break;
                case "close":if(!busy)Close();return;
                case "drag":ReleaseCapture();SendMessage(Handle,0xA1,2,0);break;
                case "minimize":WindowState=FormWindowState.Minimized;break;
                case "maximize":WindowState=WindowState==FormWindowState.Maximized?FormWindowState.Normal:FormWindowState.Maximized;break;
                default:throw new InvalidOperationException();
            }
            Send(new {id,ok=true,value=result});
        }catch{if(!IsDisposed)Send(new {id,ok=false});}
    }
}
