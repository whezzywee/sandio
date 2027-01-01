// GPU surface stays on the duplication adapter until the encoded packet is ready.
// No driver SDK install is needed. NVENC entry points come from the system driver.
#define NOMINMAX
#include <windows.h>
#include <d3d11.h>
#include <d3d10.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <codecapi.h>
#include <wmcodecdsp.h>
#include <wrl/client.h>
#include <algorithm>
#include <memory>
#include <cstring>
#include "nvEncodeAPI.h"
using Microsoft::WRL::ComPtr;
using byte8 = unsigned char;
#define HR(expr) do { HRESULT status_=(expr); if (FAILED(status_)) throw status_; } while(0)
#define NV(expr) do { auto code_=(expr); if (code_!=NV_ENC_SUCCESS) throw HRESULT(0x81000000 | code_); } while(0)
#define GUARD catch (HRESULT err) { return err; } catch (...) { return E_FAIL; }

struct Encoder {
    HMODULE module = LoadLibraryExW(L"nvEncodeAPI64.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    NV_ENCODE_API_FUNCTION_LIST api{};
    void* enc=nullptr;
    NV_ENC_REGISTERED_PTR resource=nullptr;
    NV_ENC_OUTPUT_PTR stream=nullptr;
    ComPtr<ID3D11VideoProcessor> scale;
    ComPtr<ID3D11VideoProcessorInputView> src;
    ComPtr<ID3D11VideoProcessorOutputView> dst;
    ComPtr<ID3D11Texture2D> desktop, surface;
    ComPtr<ID3D11DeviceContext> ctx;
    ComPtr<ID3D11VideoContext> vctx;
    UINT w=0,h=0;
    NV_ENC_INITIALIZE_PARAMS init{};
    NV_ENC_PRESET_CONFIG preset{};
    uint64_t seq=0;
    ~Encoder(){
        if(enc){
            if(stream) api.nvEncDestroyBitstreamBuffer(enc,stream);
            if(resource) api.nvEncUnregisterResource(enc,resource);
            api.nvEncDestroyEncoder(enc);
        }
        if(module) FreeLibrary(module);
    }
    void start(ID3D11Texture2D* texture,UINT dw,UINT dh,UINT fps,UINT bitrate){
        if(!module) throw HRESULT(E_NOINTERFACE);
        auto create=reinterpret_cast<decltype(&NvEncodeAPICreateInstance)>(GetProcAddress(module,"NvEncodeAPICreateInstance"));
        if(!create) throw HRESULT(E_NOINTERFACE);
        api.version=NV_ENCODE_API_FUNCTION_LIST_VER;
        NV(create(&api));
        w=dw; h=dh;
        ComPtr<ID3D11Device> device;
        texture->GetDevice(&device);
        device->GetImmediateContext(&ctx);
        ComPtr<ID3D11VideoDevice> video;
        HR(device.As(&video)); HR(ctx.As(&vctx));
        NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS session{};
        session.version=NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER;
        session.apiVersion=NVENCAPI_VERSION;
        session.device=device.Get();
        session.deviceType=NV_ENC_DEVICE_TYPE_DIRECTX;
        NV(api.nvEncOpenEncodeSessionEx(&session,&enc));
        init.version=NV_ENC_INITIALIZE_PARAMS_VER;
        init.encodeGUID=NV_ENC_CODEC_H264_GUID;
        init.presetGUID=NV_ENC_PRESET_P4_GUID;
        init.tuningInfo=NV_ENC_TUNING_INFO_LOW_LATENCY;
        init.encodeWidth=init.darWidth=w;
        init.encodeHeight=init.darHeight=h;
        init.frameRateNum=fps;init.frameRateDen=1;init.enablePTD=1;
        preset.version=NV_ENC_PRESET_CONFIG_VER;
        preset.presetCfg.version=NV_ENC_CONFIG_VER;
        NV(api.nvEncGetEncodePresetConfigEx(enc,init.encodeGUID,init.presetGUID,init.tuningInfo,&preset));
        auto& cfg=preset.presetCfg;
        cfg.profileGUID=NV_ENC_H264_PROFILE_HIGH_GUID;
        // Viewers ask for a whole picture when they need one. A short period makes the quality pulse.
        cfg.gopLength=fps*10;cfg.frameIntervalP=1;
        auto& rc=cfg.rcParams;
        rc.rateControlMode=NV_ENC_PARAMS_RC_VBR;
        rc.averageBitRate=bitrate;rc.maxBitRate=bitrate*5/4;
        rc.vbvBufferSize=bitrate/fps*4;
        rc.enableAQ=1;
        rc.enableLookahead=0;rc.lookaheadDepth=0;rc.zeroReorderDelay=1;
        rc.multiPass=NV_ENC_TWO_PASS_QUARTER_RESOLUTION;
        auto& avc=cfg.encodeCodecConfig.h264Config;
        avc.repeatSPSPPS=1; avc.idrPeriod=cfg.gopLength;
        avc.maxNumRefFrames=1;
        auto& vui=avc.h264VUIParameters;
        vui.videoSignalTypePresentFlag=1;vui.colourDescriptionPresentFlag=1;
        vui.colourPrimaries=NV_ENC_VUI_COLOR_PRIMARIES_BT709;
        vui.colourMatrix=NV_ENC_VUI_MATRIX_COEFFS_BT709;
        vui.transferCharacteristics=NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709;
        init.encodeConfig=&cfg;
        NV(api.nvEncInitializeEncoder(enc,&init));
        D3D11_TEXTURE2D_DESC desc{};texture->GetDesc(&desc);
        desc.BindFlags=D3D11_BIND_RENDER_TARGET;desc.MiscFlags=0;
        desc.CPUAccessFlags=0;desc.Usage=D3D11_USAGE_DEFAULT;
        HR(device->CreateTexture2D(&desc,nullptr,&desktop));
        D3D11_VIDEO_PROCESSOR_CONTENT_DESC params{};
        params.InputFrameFormat=D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
        params.InputWidth=desc.Width;params.InputHeight=desc.Height;
        params.InputFrameRate=params.OutputFrameRate={fps,1};
        params.OutputWidth=w;params.OutputHeight=h;
        params.Usage=D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;
        ComPtr<ID3D11VideoProcessorEnumerator> types;
        HR(video->CreateVideoProcessorEnumerator(&params,&types));
        HR(video->CreateVideoProcessor(types.Get(),0,&scale));
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC in{};
        in.ViewDimension=D3D11_VPIV_DIMENSION_TEXTURE2D;
        HR(video->CreateVideoProcessorInputView(desktop.Get(),types.Get(),&in,&src));
        desc.Width=w;desc.Height=h;desc.Format=DXGI_FORMAT_NV12;
        desc.BindFlags=D3D11_BIND_RENDER_TARGET;
        HR(device->CreateTexture2D(&desc,nullptr,&surface));
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC out{};
        out.ViewDimension=D3D11_VPOV_DIMENSION_TEXTURE2D;
        HR(video->CreateVideoProcessorOutputView(surface.Get(),types.Get(),&out,&dst));
        vctx->VideoProcessorSetStreamAutoProcessingMode(scale.Get(),0,FALSE);
        vctx->VideoProcessorSetStreamFrameFormat(scale.Get(),0,D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
        D3D11_VIDEO_PROCESSOR_COLOR_SPACE color{};
        color.YCbCr_Matrix=1; color.Nominal_Range=D3D11_VIDEO_PROCESSOR_NOMINAL_RANGE_16_235;
        vctx->VideoProcessorSetOutputColorSpace(scale.Get(),&color);
        NV_ENC_REGISTER_RESOURCE reg{};
        reg.version=NV_ENC_REGISTER_RESOURCE_VER;
        reg.resourceType=NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX;
        reg.width=w;reg.height=h;reg.resourceToRegister=surface.Get();reg.bufferFormat=NV_ENC_BUFFER_FORMAT_NV12;
        NV(api.nvEncRegisterResource(enc,&reg));resource=reg.registeredResource;
        NV_ENC_CREATE_BITSTREAM_BUFFER bs{};
        bs.version=NV_ENC_CREATE_BITSTREAM_BUFFER_VER;
        NV(api.nvEncCreateBitstreamBuffer(enc,&bs));stream=bs.bitstreamBuffer;
    }
    void submit(ID3D11Texture2D* tex,bool key,byte8* data,UINT capacity,UINT* len){
        if(tex){
            ctx->CopyResource(desktop.Get(),tex);
            D3D11_VIDEO_PROCESSOR_STREAM frame{};
            frame.Enable=TRUE;frame.pInputSurface=src.Get();
            HR(vctx->VideoProcessorBlt(scale.Get(),dst.Get(),0,1,&frame));
        }
        NV_ENC_MAP_INPUT_RESOURCE map{};
        map.version=NV_ENC_MAP_INPUT_RESOURCE_VER;map.registeredResource=resource;
        NV(api.nvEncMapInputResource(enc,&map));
        NV_ENC_PIC_PARAMS pic{};
        pic.version=NV_ENC_PIC_PARAMS_VER;
        pic.inputBuffer=map.mappedResource;pic.bufferFmt=map.mappedBufferFmt;
        pic.inputWidth=w;pic.inputHeight=h;pic.outputBitstream=stream;
        pic.pictureStruct=NV_ENC_PIC_STRUCT_FRAME;pic.inputTimeStamp=seq++;
        if(key) pic.encodePicFlags=NV_ENC_PIC_FLAG_FORCEIDR|NV_ENC_PIC_FLAG_OUTPUT_SPSPPS;
        NV_ENC_LOCK_BITSTREAM lock{};
        lock.version=NV_ENC_LOCK_BITSTREAM_VER; lock.outputBitstream=stream;
        auto result=api.nvEncEncodePicture(enc,&pic);
        if(result==NV_ENC_SUCCESS) result=api.nvEncLockBitstream(enc,&lock);
        if(result==NV_ENC_SUCCESS){
            *len=lock.bitstreamSizeInBytes;
            if(*len<=capacity) memcpy(data,lock.bitstreamBufferPtr,*len);
            result=api.nvEncUnlockBitstream(enc,stream);
        }
        NV(api.nvEncUnmapInputResource(enc,map.mappedResource));
        NV(result);
        if(*len>capacity || !*len) throw HRESULT(E_FAIL);
    }
};
// Change only rate control between pictures. Keep the reference chain intact.
extern "C" HRESULT gpu_rate(Encoder* s, UINT bps) try {
    auto& rc=s->preset.presetCfg.rcParams;
    auto previous=rc;
    rc.averageBitRate=bps;
    rc.maxBitRate=bps*5/4;
    rc.vbvBufferSize=bps/s->init.frameRateNum*4;
    NV_ENC_RECONFIGURE_PARAMS params{};
    params.version=NV_ENC_RECONFIGURE_PARAMS_VER;
    params.reInitEncodeParams=s->init;
    auto result=s->api.nvEncReconfigureEncoder(s->enc,&params);
    if(result!=NV_ENC_SUCCESS)rc=previous;
    NV(result);
    return S_OK;
} GUARD
extern "C" HRESULT gpu_open(Encoder** result,ID3D11Texture2D* tex,UINT w,UINT h,UINT fps,UINT bps) try{
    auto s=std::make_unique<Encoder>();s->start(tex,w,h,fps,bps);*result=s.release();return S_OK;
} GUARD
extern "C" HRESULT gpu_encode(Encoder* s,ID3D11Texture2D* tex,int key,byte8* data,UINT cap,UINT* size) try{
    s->submit(tex,key!=0,data,cap,size);return S_OK;
} GUARD
extern "C" void gpu_close(Encoder* s){delete s;}


struct Media {
    HRESULT com=CoInitializeEx(nullptr,COINIT_MULTITHREADED);
    HRESULT mf=MFStartup(MF_VERSION,MFSTARTUP_LITE);
    ~Media(){if(SUCCEEDED(mf)) MFShutdown(); if(SUCCEEDED(com)) CoUninitialize();}
};
struct Decoder: Media {
    ComPtr<ID3D11Device> device;
    ComPtr<ID3D11DeviceContext> context;
    ComPtr<IMFDXGIDeviceManager> manager;
    ComPtr<ID3D11Texture2D> staging;
    bool accelerated=false;
    ComPtr<IMFTransform> mft;
    ComPtr<IMFSample> output;
    DWORD stride=0,rows=0;
    UINT w,h;
    LONGLONG pts=0;
    void choose(){
        for(DWORD n=0;;++n){
            ComPtr<IMFMediaType> type;
            HR(mft->GetOutputAvailableType(0,n,&type));
            GUID id;HR(type->GetGUID(MF_MT_SUBTYPE,&id));
            if(id!=MFVideoFormat_NV12)continue;
            UINT width,height;
            HR(MFGetAttributeSize(type.Get(),MF_MT_FRAME_SIZE,&width,&height));
            if(width<w || height<h || width>w+32 || height>h+32)throw HRESULT(E_INVALIDARG);
            HR(mft->SetOutputType(0,type.Get(),0));
            stride=MFGetAttributeUINT32(type.Get(),MF_MT_DEFAULT_STRIDE,width);
            rows=height;
            MFT_OUTPUT_STREAM_INFO info{};
            HR(mft->GetOutputStreamInfo(0,&info));
            if(stride<w || stride>8192 || info.cbSize>(32u<<20))throw HRESULT(E_FAIL);
            output.Reset();
            if(!(info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES)){
                ComPtr<IMFMediaBuffer> buffer;
                HR(MFCreateMemoryBuffer(std::max<DWORD>(info.cbSize,stride*rows*3/2),&buffer));
                HR(MFCreateSample(&output)); HR(output->AddBuffer(buffer.Get()));
            }
            return;
        }
    }
    void enable_dxva(){
        HR(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT|D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            nullptr,0,D3D11_SDK_VERSION,&device,nullptr,&context));
        ComPtr<ID3D10Multithread> guard;
        HR(device.As(&guard));
        guard->SetMultithreadProtected(TRUE);
        UINT token=0;
        HR(MFCreateDXGIDeviceManager(&token,&manager));
        HR(manager->ResetDevice(device.Get(),token));
        HR(mft->ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER,reinterpret_cast<ULONG_PTR>(manager.Get())));
    }
    void read_surface(IMFDXGIBuffer* frame,byte8* dst){
        ComPtr<ID3D11Texture2D> texture;
        HR(frame->GetResource(IID_PPV_ARGS(&texture)));
        UINT sub=0;
        HR(frame->GetSubresourceIndex(&sub));
        D3D11_TEXTURE2D_DESC desc{};
        texture->GetDesc(&desc);
        if(desc.Format!=DXGI_FORMAT_NV12 || desc.Width<w || desc.Height<h ||
           desc.Width>w+256 || desc.Height>h+256 || desc.MipLevels!=1 ||
           sub>=desc.ArraySize) throw HRESULT(E_INVALIDARG);
        D3D11_TEXTURE2D_DESC prev{};
        if(staging)staging->GetDesc(&prev);
        if(prev.Width!=desc.Width || prev.Height!=desc.Height){
            desc.ArraySize=1;desc.BindFlags=0;desc.MiscFlags=0;
            desc.Usage=D3D11_USAGE_STAGING;desc.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
            staging.Reset();
            HR(device->CreateTexture2D(&desc,nullptr,&staging));
        }
        context->CopySubresourceRegion(staging.Get(),0,0,0,0,texture.Get(),sub,nullptr);
        D3D11_MAPPED_SUBRESOURCE mapped{};
        HR(context->Map(staging.Get(),0,D3D11_MAP_READ,0,&mapped));
        auto p=static_cast<const byte8*>(mapped.pData);
        if(mapped.RowPitch<w){context->Unmap(staging.Get(),0);throw HRESULT(E_FAIL);}
        for(UINT i=0;i<h;i++)memcpy(dst+i*w,p+i*mapped.RowPitch,w);
        for(UINT i=0;i<h/2;i++)memcpy(dst+(h+i)*w,p+(desc.Height+i)*mapped.RowPitch,w);
        context->Unmap(staging.Get(),0);
        accelerated=true;
    }
    void start(UINT width,UINT height,bool gpu){
        HR(mf);w=width;h=height;
        HR(CoCreateInstance(CLSID_CMSH264DecoderMFT,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&mft)));
        // This decoder requires a UINT32 transform attribute. Setting a
        // VT_BOOL through ICodecAPI silently left dozens of frames buffered.
        ComPtr<IMFAttributes> settings;
        HR(mft->GetAttributes(&settings));
        HR(settings->SetUINT32(CODECAPI_AVLowLatencyMode,TRUE));
        HR(settings->SetUINT32(CODECAPI_AVDecNumWorkerThreads,2));
        if(gpu)enable_dxva();
        ComPtr<IMFMediaType> input;
        HR(MFCreateMediaType(&input));
        HR(input->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Video));
        HR(input->SetGUID(MF_MT_SUBTYPE,MFVideoFormat_H264));
        HR(input->SetUINT32(MF_MT_INTERLACE_MODE,MFVideoInterlace_Progressive));
        HR(MFSetAttributeSize(input.Get(),MF_MT_FRAME_SIZE,w,h));
        HR(mft->SetInputType(0,input.Get(),0));
        choose();
        HR(mft->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,0));
        HR(mft->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM,0));
    }
    bool decode(const byte8* data,UINT len,byte8* nv12){
        ComPtr<IMFSample> sample;
        ComPtr<IMFMediaBuffer> input;
        HR(MFCreateSample(&sample));HR(MFCreateMemoryBuffer(len,&input));
        BYTE* p; HR(input->Lock(&p,nullptr,nullptr));memcpy(p,data,len); HR(input->Unlock());
        HR(input->SetCurrentLength(len));HR(sample->AddBuffer(input.Get()));
        HR(sample->SetSampleTime(pts));HR(sample->SetSampleDuration(166667));pts+=166667;
        HR(mft->ProcessInput(0,sample.Get(),0));
        for(int tries=0;tries<4;tries++){
            MFT_OUTPUT_DATA_BUFFER buf{};DWORD state=0;buf.pSample=output.Get();
            if(output){
                ComPtr<IMFMediaBuffer> reusable;
                HR(output->GetBufferByIndex(0,&reusable));
                HR(reusable->SetCurrentLength(0));
                HR(output->DeleteAllItems());
            }
            HRESULT result=mft->ProcessOutput(0,1,&buf,&state);
            if(buf.pEvents)buf.pEvents->Release();
            ComPtr<IMFSample> owned;
            if(buf.pSample!=output.Get())owned.Attach(buf.pSample);
            if(result==MF_E_TRANSFORM_NEED_MORE_INPUT)return false;
            if(result==MF_E_TRANSFORM_STREAM_CHANGE){choose();continue;}
            HR(result);
            if(!buf.pSample)throw HRESULT(E_FAIL);
            ComPtr<IMFMediaBuffer> frame;
            if(manager){
                HR(buf.pSample->GetBufferByIndex(0,&frame));
                ComPtr<IMFDXGIBuffer> surface;
                if(SUCCEEDED(frame.As(&surface))){
                    read_surface(surface.Get(),nv12);
                    return true;
                }
                frame.Reset();
            }
            accelerated=false;
            HR(buf.pSample->ConvertToContiguousBuffer(&frame));
            DWORD size=0;HR(frame->Lock(&p,nullptr,&size));
            if(size<stride*(rows+h/2)){frame->Unlock();throw HRESULT(E_FAIL);}
            for(UINT i=0;i<h;i++)memcpy(nv12+i*w,p+i*stride,w);
            for(UINT i=0;i<h/2;i++)memcpy(nv12+(h+i)*w,p+(rows+i)*stride,w);
            HR(frame->Unlock());
            return true;
        }
        throw HRESULT(E_FAIL);
    }
};
extern "C" HRESULT video_open(Decoder** out,UINT w,UINT h,int gpu) try{
    auto d=std::make_unique<Decoder>();d->start(w,h,gpu!=0);*out=d.release();return S_OK;
} GUARD
extern "C" HRESULT video_read(Decoder* d,const byte8* bytes,UINT len,byte8* nv12) try{
    if(!d->decode(bytes,len,nv12))return S_FALSE;
    return d->accelerated?2:S_OK;
} GUARD
extern "C" void video_close(Decoder* d){delete d;}

// The visible part of a decoded frame, upright, as packed BGRA. Decoders may announce
// the real format only with the first frame, and phones store upright video sideways.
struct Picture {
    UINT w=0,h=0; // After turning.
    std::unique_ptr<BYTE[]> pixels;
    void shape(IMFSourceReader* reader,DWORD track){
        ComPtr<IMFMediaType> type;HR(reader->GetCurrentMediaType(track,&type));
        UINT fw=0,fh=0;HR(MFGetAttributeSize(type.Get(),MF_MT_FRAME_SIZE,&fw,&fh));
        if(!fw||!fh||fw>4096||fh>4096||fw*fh>9000000)throw HRESULT(E_INVALIDARG);
        stride=static_cast<LONG>(MFGetAttributeUINT32(type.Get(),MF_MT_DEFAULT_STRIDE,fw*4));
        if(stride<-32768||stride>32768||std::abs(stride)<static_cast<LONG>(fw*4))throw HRESULT(E_INVALIDARG);
        x=y=0;sw=fw;sh=fh;rows=fh;
        MFVideoArea area{};
        if(SUCCEEDED(type->GetBlob(MF_MT_MINIMUM_DISPLAY_APERTURE,reinterpret_cast<BYTE*>(&area),sizeof(area),nullptr))){
            const LONG ax=area.OffsetX.value,ay=area.OffsetY.value,aw=area.Area.cx,ah=area.Area.cy;
            if(ax>=0&&ay>=0&&aw>0&&ah>0&&ax<=static_cast<LONG>(fw)-aw&&ay<=static_cast<LONG>(fh)-ah){x=ax;y=ay;sw=aw;sh=ah;}
        }
        ComPtr<IMFMediaType> native;turn=0;
        if(SUCCEEDED(reader->GetNativeMediaType(track,0,&native)))turn=MFGetAttributeUINT32(native.Get(),MF_MT_VIDEO_ROTATION,0);
        if(turn!=90&&turn!=180&&turn!=270)turn=0;
        const bool side=turn==90||turn==270;
        w=side?sh:sw;h=side?sw:sh;
        pixels.reset(new BYTE[static_cast<size_t>(w)*h*4]);
    }
    void copy(IMFSample* sample){
        ComPtr<IMFMediaBuffer> frame;HR(sample->ConvertToContiguousBuffer(&frame));
        BYTE* p;DWORD len;HR(frame->Lock(&p,nullptr,&len));
        const size_t pitch=std::abs(stride);
        if(len<rows*pitch){frame->Unlock();throw HRESULT(E_FAIL);}
        for(UINT j=0;j<sh;j++){
            const UINT row=y+j;
            const BYTE* line=p+(stride<0?rows-row-1:row)*pitch+x*4;
            if(!turn){memcpy(pixels.get()+static_cast<size_t>(w)*4*j,line,w*4);continue;}
            for(UINT i=0;i<sw;i++){
                // The stored frame is turned counter-clockwise by this angle.
                const UINT dx=turn==90?sh-1-j:turn==180?sw-1-i:j;
                const UINT dy=turn==90?i:turn==180?sh-1-j:sw-1-i;
                memcpy(pixels.get()+(static_cast<size_t>(dy)*w+dx)*4,line+i*4,4);
            }
        }
        HR(frame->Unlock());
    }
private:
    LONG stride=0;UINT x=0,y=0,sw=0,sh=0,rows=0,turn=0;
};

// Import only local video. The source reader is bound to a byte stream, never a URL.
using ClipCallback=int (*)(void*,const BYTE*,UINT,UINT,LONGLONG);
extern "C" HRESULT clip_read(const wchar_t* path,void* user,ClipCallback cb) try{
    Media media;HR(media.mf);
    ComPtr<IMFByteStream> file;
    HR(MFCreateFile(MF_ACCESSMODE_READ,MF_OPENMODE_FAIL_IF_NOT_EXIST,MF_FILEFLAGS_NONE,path,&file));
    ComPtr<IMFAttributes> opts;HR(MFCreateAttributes(&opts,2));
    HR(opts->SetUINT32(MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,TRUE));
    HR(opts->SetUINT32(MF_READWRITE_DISABLE_CONVERTERS,FALSE));
    ComPtr<IMFSourceReader> reader;
    HR(MFCreateSourceReaderFromByteStream(file.Get(),opts.Get(),&reader));
    const auto track=MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    HR(reader->SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS,FALSE));
    HR(reader->SetStreamSelection(track,TRUE));
    ComPtr<IMFMediaType> type;HR(MFCreateMediaType(&type));
    HR(type->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Video));
    HR(type->SetGUID(MF_MT_SUBTYPE,MFVideoFormat_RGB32));
    HR(reader->SetCurrentMediaType(track,nullptr,type.Get()));
    Picture picture;picture.shape(reader.Get(),track);
    LONGLONG first=-1,next=0;
    for(int i=0;i<1200;i++){
        DWORD flags=0;LONGLONG ts=0;ComPtr<IMFSample> sample;
        HR(reader->ReadSample(track,0,nullptr,&flags,&ts,&sample));
        if(flags & MF_SOURCE_READERF_ENDOFSTREAM)break;
        if(flags & MF_SOURCE_READERF_ERROR)throw HRESULT(E_FAIL);
        if(flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED)picture.shape(reader.Get(),track);
        if(!sample)continue;
        if(first<0)first=std::max<LONGLONG>(0,ts);
        ts=std::max<LONGLONG>(0,ts)-first;
        if(ts<next)continue;
        if(ts>=100000000)break;
        next=(ts/1000000+1)*1000000;
        picture.copy(sample.Get());
        if(!cb(user,picture.pixels.get(),picture.w,picture.h,ts/10000)) break;
    }
    return S_OK;
} GUARD

#include "stream.inl"
