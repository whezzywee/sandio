// Read-only COM adapter. Media Foundation sees a seekable stream, never a URL.
// The reader can fetch a trailing MP4 index without downloading the movie.
#include <mutex>
using Fetch = int (*)(void*,UINT64,BYTE*,UINT);
using Emit = int (*)(void*,const BYTE*,UINT,UINT,LONGLONG);
class RangeStream final : public IStream {
    volatile LONG count=1;
    UINT64 offset=0, length;
    std::mutex guard;
    void* src;
    Fetch fetch;
public:
    RangeStream(UINT64 size,void* source,Fetch f):length(size),src(source),fetch(f){}
    void detach(){std::lock_guard<std::mutex> lock(guard);src=nullptr;}
    STDMETHODIMP QueryInterface(REFIID iid,void** result) override{
        if(!result)return E_POINTER;
        *result=nullptr;
        if(iid!=IID_IUnknown && iid!=IID_ISequentialStream && iid!=IID_IStream)return E_NOINTERFACE;
        *result=static_cast<IStream*>(this);AddRef();return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef() override{return InterlockedIncrement(&count);}
    ULONG STDMETHODCALLTYPE Release() override{auto n=InterlockedDecrement(&count);if(!n)delete this;return n;}
    STDMETHODIMP Read(void* dest,ULONG n,ULONG* done) override{
        std::lock_guard<std::mutex> lock(guard);
        if(done)*done=0;
        if(!src||(!dest&&n))return STG_E_READFAULT;
        const UINT bytes=static_cast<UINT>(std::min<UINT64>(n,length-offset));
        if(bytes && !fetch(src,offset,static_cast<BYTE*>(dest),bytes))return STG_E_READFAULT;
        offset+=bytes;
        if(done)*done=bytes;
        return n==bytes?S_OK:S_FALSE;
    }
    STDMETHODIMP Seek(LARGE_INTEGER move,DWORD origin,ULARGE_INTEGER* pos) override{
        std::lock_guard<std::mutex> lock(guard);
        if(origin>STREAM_SEEK_END)return STG_E_INVALIDFUNCTION;
        UINT64 base=origin==STREAM_SEEK_SET?0:origin==STREAM_SEEK_CUR?offset:length;
        UINT64 result=base+static_cast<UINT64>(move.QuadPart);
        if(result>length)return STG_E_INVALIDFUNCTION;
        offset=result;
        if(pos)pos->QuadPart=offset;
        return S_OK;
    }
    STDMETHODIMP Stat(STATSTG* st,DWORD) override{
        if(!st)return E_POINTER;
        *st={};st->type=STGTY_STREAM;st->cbSize.QuadPart=length;st->grfMode=STGM_READ;return S_OK;
    }
    STDMETHODIMP Write(const void*,ULONG,ULONG*) override{return STG_E_ACCESSDENIED;}
    STDMETHODIMP SetSize(ULARGE_INTEGER) override{return STG_E_ACCESSDENIED;}
    STDMETHODIMP CopyTo(IStream*,ULARGE_INTEGER,ULARGE_INTEGER*,ULARGE_INTEGER*) override{return E_NOTIMPL;}
    STDMETHODIMP Commit(DWORD) override{return STG_E_ACCESSDENIED;}
    STDMETHODIMP Revert() override{return E_NOTIMPL;}
    STDMETHODIMP LockRegion(ULARGE_INTEGER,ULARGE_INTEGER,DWORD) override{return E_NOTIMPL;}
    STDMETHODIMP UnlockRegion(ULARGE_INTEGER,ULARGE_INTEGER,DWORD) override{return E_NOTIMPL;}
    STDMETHODIMP Clone(IStream**) override{return E_NOTIMPL;}
};
struct DetachSource {RangeStream* stream;~DetachSource(){stream->detach();stream->Release();}};
extern "C" HRESULT stream_video(UINT64 size,void* src,Fetch fetch,void* user,Emit emit) try{
    Media media;HR(media.mf);
    DetachSource bridge{new RangeStream(size,src,fetch)};
    ComPtr<IMFByteStream> file; HR(MFCreateMFByteStreamOnStream(bridge.stream,&file));
    ComPtr<IMFAttributes> opts;HR(MFCreateAttributes(&opts,2));
    HR(opts->SetUINT32(MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,TRUE));
    ComPtr<IMFSourceReader> reader;HR(MFCreateSourceReaderFromByteStream(file.Get(),opts.Get(),&reader));
    const DWORD video=MF_SOURCE_READER_FIRST_VIDEO_STREAM, audio=MF_SOURCE_READER_FIRST_AUDIO_STREAM;
    HR(reader->SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS,FALSE));
    HR(reader->SetStreamSelection(video,TRUE));
    ComPtr<IMFMediaType> type;HR(MFCreateMediaType(&type));
    HR(type->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Video));HR(type->SetGUID(MF_MT_SUBTYPE,MFVideoFormat_RGB32));
    HR(reader->SetCurrentMediaType(video,nullptr,type.Get()));
    ComPtr<IMFMediaType> current;HR(reader->GetCurrentMediaType(video,&current));
    UINT w,h;HR(MFGetAttributeSize(current.Get(),MF_MT_FRAME_SIZE,&w,&h));
    if(!w||!h||w>4096||h>4096||w*h>9000000)throw HRESULT(E_INVALIDARG);
    LONG stride=static_cast<LONG>(MFGetAttributeUINT32(current.Get(),MF_MT_DEFAULT_STRIDE,w*4));
    if(stride<-32768||stride>32768||std::abs(stride)<static_cast<LONG>(w*4))throw HRESULT(E_INVALIDARG);
    UINT rate=0,channels=0;
    if(SUCCEEDED(reader->SetStreamSelection(audio,TRUE))){
        ComPtr<IMFMediaType> pcm,fmt;HR(MFCreateMediaType(&pcm));
        HR(pcm->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Audio));HR(pcm->SetGUID(MF_MT_SUBTYPE,MFAudioFormat_PCM));
        if(SUCCEEDED(reader->SetCurrentMediaType(audio,nullptr,pcm.Get())) &&
           SUCCEEDED(reader->GetCurrentMediaType(audio,&fmt)) &&
           MFGetAttributeUINT32(fmt.Get(),MF_MT_AUDIO_BITS_PER_SAMPLE,0)==16){
            rate=MFGetAttributeUINT32(fmt.Get(),MF_MT_AUDIO_SAMPLES_PER_SECOND,0);
            channels=MFGetAttributeUINT32(fmt.Get(),MF_MT_AUDIO_NUM_CHANNELS,0);
        }
        if(!channels||channels>2||rate<8000||rate>192000){channels=0;HR(reader->SetStreamSelection(audio,FALSE));}
    }
    std::unique_ptr<BYTE[]> pixels(new BYTE[w*h*4]);
    LONGLONG next=0;
    for(;;){
        DWORD flags=0,stream=0;LONGLONG ts=0;ComPtr<IMFSample> sample;
        HR(reader->ReadSample(MF_SOURCE_READER_ANY_STREAM,0,&stream,&flags,&ts,&sample));
        if(flags & MF_SOURCE_READERF_ENDOFSTREAM){
            ComPtr<IMFMediaType> done;HR(reader->GetCurrentMediaType(stream,&done));GUID kind;HR(done->GetGUID(MF_MT_MAJOR_TYPE,&kind));
            if(kind==MFMediaType_Video)break;
            HR(reader->SetStreamSelection(stream,FALSE));continue;
        }
        if(flags & (MF_SOURCE_READERF_ERROR|MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED))throw HRESULT(E_FAIL);
        if(!sample)continue;
        ComPtr<IMFMediaType> selected;HR(reader->GetCurrentMediaType(stream,&selected));GUID kind;HR(selected->GetGUID(MF_MT_MAJOR_TYPE,&kind));
        if(kind==MFMediaType_Video && ts<next)continue;
        ComPtr<IMFMediaBuffer> frame;HR(sample->ConvertToContiguousBuffer(&frame));
        BYTE* p;DWORD len;HR(frame->Lock(&p,nullptr,&len));
        if(kind==MFMediaType_Audio){
            // h=0 marks PCM. The packed field stores sample rate and channel count.
            int more=channels && len<=(1u<<20) && emit(user,p,len,0,(static_cast<LONGLONG>(rate)<<8)|channels);
            HR(frame->Unlock());if(!more)break;
        }else{
            if(len<h*std::abs(stride)){frame->Unlock();throw HRESULT(E_FAIL);}
            for(UINT y=0;y<h;y++)memcpy(pixels.get()+w*4*y,p+(stride<0?h-y-1:y)*std::abs(stride),w*4);
            HR(frame->Unlock());
            if(!emit(user,pixels.get(),w,h,ts/10000))break;
            next=(ts/333333+1)*333333;
        }
    }
    return S_OK;
} GUARD
