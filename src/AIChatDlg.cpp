#include "AIChat.h"
#include "AIChatDlg.h"
#include "ChatMarkdown.h"
#include <windowsx.h>
#include <algorithm>
#include <memory>
#include <new>
#include <string>
#include <sstream>
#include <commctrl.h>
#include <process.h>
#include <commdlg.h>
#include <cderr.h>
#include <wincrypt.h>
#include <wincodec.h>
#include <wrl/client.h>
#include <filesystem>
#include <fstream>

#pragma comment(lib, "comctl32.lib")
#pragma comment(lib, "comdlg32.lib")
#pragma comment(lib, "crypt32.lib")
#pragma comment(lib, "ole32.lib")
#pragma comment(lib, "windowscodecs.lib")
#pragma comment(lib, "uuid.lib")

static const int BUBBLE_PAD_X = 12;
static const int BUBBLE_PAD_Y = 8;
static const int BUBBLE_RADIUS = 10;
static const int BUBBLE_MARGIN = 8;
static constexpr size_t MAX_CHAT_IMAGES = 3;
static constexpr size_t MAX_IMAGE_BYTES = 10 * 1024 * 1024;
static constexpr char PNG_SIGNATURE[] = "\x89PNG\r\n\x1a\n";

static COLORREF DarkBg()          { return RGB(0x1e, 0x1e, 0x1e); }
static COLORREF LightBg()         { return RGB(0xf0, 0xf0, 0xf0); }
static COLORREF UserFill(bool dark) { return dark ? RGB(0x25, 0x33, 0x41) : RGB(0xe8, 0xf0, 0xfe); }
static COLORREF AsstFill(bool dark) { return dark ? RGB(0x2a, 0x2a, 0x2a) : RGB(0xff, 0xff, 0xff); }
static COLORREF UserText(bool dark) { return dark ? RGB(0xe6, 0xe6, 0xe6) : RGB(0x1a, 0x1a, 0x1a); }
static COLORREF AsstText(bool dark) { return dark ? RGB(0xcc, 0xcc, 0xcc) : RGB(0x1a, 0x1a, 0x1a); }
static COLORREF RoleLabel(bool dark) { return dark ? RGB(0x88, 0x88, 0x88) : RGB(0x88, 0x88, 0x88); }
static COLORREF AsstBorder(bool dark) { return dark ? RGB(0x3a, 0x3a, 0x3a) : RGB(0xe0, 0xe0, 0xe0); }

static std::wstring Utf8ToWide(const std::string& utf8)
{
    if (utf8.empty()) return L"";
    int len = MultiByteToWideChar(CP_UTF8, 0, utf8.c_str(), (int)utf8.size(), nullptr, 0);
    std::wstring wide(len, 0);
    MultiByteToWideChar(CP_UTF8, 0, utf8.c_str(), (int)utf8.size(), &wide[0], len);
    return wide;
}

extern void LoadConfig(HttpClient& client);
extern void SaveConfig(const HttpClient& client);

AIChatDlg::AIChatDlg()
{
}

AIChatDlg::~AIChatDlg()
{
}

void AIChatDlg::Init(HINSTANCE hInst, HWND hNpp)
{
    m_hInst = hInst;
    m_hNpp = hNpp;

    LoadConfig(m_httpClient);

    m_hWnd = CreateDialogParam(hInst, MAKEINTRESOURCE(IDD_AICHAT_DIALOG),
        hNpp, DlgProc, (LPARAM)this);
}

void AIChatDlg::Show()
{
    if (m_hWnd)
    {
        SendMessage(m_hNpp, NPPM_DMMSHOW, 0, (LPARAM)m_hWnd);
        SetFocus(m_hInputEdit);
    }
}

void AIChatDlg::Hide()
{
    if (m_hWnd)
        SendMessage(m_hNpp, NPPM_DMMHIDE, 0, (LPARAM)m_hWnd);
}

bool AIChatDlg::IsVisible() const
{
    return IsWindowVisible(m_hWnd) != FALSE;
}

void AIChatDlg::SetSelectedText(const std::wstring& text)
{
    m_selectedText = text;
}

void AIChatDlg::OnNppDarkModeChanged()
{
    UpdateDarkMode();
}

INT_PTR CALLBACK AIChatDlg::DlgProc(HWND hWnd, UINT msg, WPARAM wParam, LPARAM lParam)
{
    AIChatDlg* pDlg = nullptr;

    if (msg == WM_INITDIALOG)
    {
        pDlg = reinterpret_cast<AIChatDlg*>(lParam);
        SetWindowLongPtr(hWnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(pDlg));
        pDlg->m_hWnd = hWnd;
        pDlg->OnCreate();
        return TRUE;
    }

    pDlg = reinterpret_cast<AIChatDlg*>(GetWindowLongPtr(hWnd, GWLP_USERDATA));
    if (pDlg)
        return pDlg->HandleMessage(msg, wParam, lParam);
    return FALSE;
}

INT_PTR AIChatDlg::HandleMessage(UINT msg, WPARAM wParam, LPARAM lParam)
{
    switch (msg)
    {
    case WM_CHAT_STREAM:
    {
        std::unique_ptr<std::string> data(reinterpret_cast<std::string*>(lParam));
        OnChatStream(*data);
        break;
    }

    case WM_CHAT_DONE:
    {
        std::unique_ptr<std::string> error(reinterpret_cast<std::string*>(lParam));
        OnChatDone(wParam != 0, error ? *error : std::string());
        break;
    }

    case WM_SIZE:
        OnSize();
        break;

    case WM_TIMER:
        if (wParam == THINK_TIMER_ID)
            OnThinkTimer();
        break;

    case WM_COMMAND:
        switch (LOWORD(wParam))
        {
        case IDC_CHAT_SEND:
            OnSend();
            break;
        case IDC_CHAT_CLEAR:
            OnClear();
            break;
        case IDC_CHAT_INSERT:
            OnInsert();
            break;
        case IDC_CHAT_IMAGE:
            OnImage();
            break;
        }
        break;

    case WM_CONTEXTMENU:
        if ((HWND)wParam == m_hChatList)
        {
            POINT pt = {GET_X_LPARAM(lParam), GET_Y_LPARAM(lParam)};
            const POINT screen = pt;
            ScreenToClient(m_hChatList, &pt);
            int itemIndex = BubbleAt(pt.y);
            if (itemIndex >= 0)
            {
                HMENU hMenu = CreatePopupMenu();
                AppendMenuW(hMenu, MF_STRING, 1, L"Copy Message");
                int cmd = TrackPopupMenu(hMenu, TPM_RETURNCMD | TPM_NONOTIFY,
                                         screen.x, screen.y, 0, m_hWnd, nullptr);
                DestroyMenu(hMenu);

                if (cmd == 1)
                {
                    const std::wstring& text = m_bubbles[itemIndex].content;
                    if (!text.empty() && OpenClipboard(m_hWnd))
                    {
                        EmptyClipboard();
                        HGLOBAL hGlobal = GlobalAlloc(GMEM_MOVEABLE, (text.size() + 1) * sizeof(wchar_t));
                        if (hGlobal)
                        {
                            wchar_t* p = (wchar_t*)GlobalLock(hGlobal);
                            wcscpy_s(p, text.size() + 1, text.c_str());
                            GlobalUnlock(hGlobal);
                            SetClipboardData(CF_UNICODETEXT, hGlobal);
                        }
                        CloseClipboard();
                        SetStatus(L"Message copied to clipboard.");
                    }
                }
            }
        }
        break;

    case WM_MOUSEWHEEL:
    {
        RECT chat{};
        GetWindowRect(m_hChatList, &chat);
        POINT pt = {GET_X_LPARAM(lParam), GET_Y_LPARAM(lParam)};
        if (PtInRect(&chat, pt))
            return SendMessage(m_hChatList, msg, wParam, lParam);
        break;
    }

    case WM_DESTROY:
        OnDestroy();
        break;

    case WM_NOTIFY:
    {
        LPNMHDR nmhdr = reinterpret_cast<LPNMHDR>(lParam);
        if (nmhdr->code == DMN_CLOSE)
            StopThinking();
        else if (nmhdr->code == DMN_DOCK)
            UpdateDarkMode();
        break;
    }
    }
    return FALSE;
}

void AIChatDlg::OnCreate()
{
    m_hChatList = GetDlgItem(m_hWnd, IDC_CHAT_EDIT);
    m_hInputEdit = GetDlgItem(m_hWnd, IDC_CHAT_INPUT);
    m_hSendBtn = GetDlgItem(m_hWnd, IDC_CHAT_SEND);
    m_hClearBtn = GetDlgItem(m_hWnd, IDC_CHAT_CLEAR);
    m_hInsertBtn = GetDlgItem(m_hWnd, IDC_CHAT_INSERT);
    m_hImageBtn = GetDlgItem(m_hWnd, IDC_CHAT_IMAGE);
    m_hStatusText = GetDlgItem(m_hWnd, IDC_STATUS_TEXT);

    SetWindowSubclass(m_hChatList, ChatViewProc, 0, reinterpret_cast<DWORD_PTR>(this));
    SetWindowSubclass(m_hInputEdit, ChatInputProc, 0, reinterpret_cast<DWORD_PTR>(this));
    SendMessage(m_hNpp, NPPM_MODELESSDIALOG, MODELESSDIALOGADD, (LPARAM)m_hWnd);
    EnableWindow(m_hInsertBtn, FALSE);
    SetStatus(L"Ready.");
    UpdateDarkMode();
}

void AIChatDlg::OnDestroy()
{
    StopThinking();
    SendMessage(m_hNpp, NPPM_MODELESSDIALOG, MODELESSDIALOGREMOVE, (LPARAM)m_hWnd);
    RemoveWindowSubclass(m_hChatList, ChatViewProc, 0);
    RemoveWindowSubclass(m_hInputEdit, ChatInputProc, 0);
    m_hWnd = nullptr;
}

LRESULT CALLBACK AIChatDlg::ChatInputProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam,
                                         UINT_PTR, DWORD_PTR data)
{
    auto* dlg = reinterpret_cast<AIChatDlg*>(data);
    if ((msg == WM_PASTE || (msg == WM_CHAR && wParam == 0x16) ||
         (msg == WM_KEYDOWN && wParam == VK_INSERT && GetKeyState(VK_SHIFT) < 0)) &&
        dlg->TryPasteImage())
        return 0;

    if (msg == WM_CHAR && wParam == L'\r' && GetKeyState(VK_SHIFT) >= 0 && GetKeyState(VK_CONTROL) >= 0)
    {
        if (!(HIWORD(lParam) & KF_REPEAT))
            dlg->OnSend();
        return 0;
    }
    return DefSubclassProc(hwnd, msg, wParam, lParam);
}

void AIChatDlg::OnSize()
{
    if (!m_hChatList || !m_hInputEdit || !m_hSendBtn)
        return;

    RECT rc;
    GetClientRect(m_hWnd, &rc);

    int margin = 6;
    int gap = 5;
    int btnHeight = 26;
    int statusHeight = 24;
    int inputHeight = 55;

    int btnAreaBottom = rc.bottom - margin;
    int btnAreaTop = btnAreaBottom - btnHeight;
    int imageTop = btnAreaTop - gap - btnHeight;
    int inputBottom = imageTop - gap;
    int inputTop = inputBottom - inputHeight;
    int statusBottom = inputTop - gap;
    int statusTop = statusBottom - statusHeight;
    int listHeight = statusTop - margin - gap;

    if (listHeight < 40) listHeight = 40;

    MoveWindow(m_hChatList, margin, margin,
        rc.right - margin * 2, listHeight, FALSE);

    MoveWindow(m_hStatusText, margin, listHeight + margin + gap,
        rc.right - margin * 2, statusHeight, TRUE);

    MoveWindow(m_hInputEdit, margin, inputTop,
        rc.right - margin * 2, inputHeight, TRUE);

    MoveWindow(m_hImageBtn, margin, imageTop, rc.right - margin * 2, btnHeight, TRUE);

    int btnWidth = (std::max)(0L, (rc.right - margin * 2 - gap * 2) / 3);
    MoveWindow(m_hSendBtn, margin, btnAreaTop, btnWidth, btnHeight, TRUE);
    MoveWindow(m_hClearBtn, margin + btnWidth + gap, btnAreaTop, btnWidth, btnHeight, TRUE);
    MoveWindow(m_hInsertBtn, margin + (btnWidth + gap) * 2, btnAreaTop, btnWidth, btnHeight, TRUE);
    RefreshChat(0);
    InvalidateRect(m_hWnd, nullptr, TRUE);
}

void AIChatDlg::StartThinking(const std::wstring& modelName)
{
    m_thinking = true;
    m_thinkDotCount = 0;
    SetStatus(L"Thinking " + modelName);
    SetTimer(m_hWnd, THINK_TIMER_ID, 400, nullptr);
}

void AIChatDlg::StopThinking()
{
    if (m_thinking)
    {
        m_thinking = false;
        KillTimer(m_hWnd, THINK_TIMER_ID);
    }
}

void AIChatDlg::OnThinkTimer()
{
    if (!m_thinking) return;
    m_thinkDotCount = (m_thinkDotCount + 1) % 4;
    std::wstring dots;
    for (int i = 0; i < m_thinkDotCount; ++i) dots += L".";
    SetStatus(L"Thinking" + dots + L"  [" + m_httpClient.GetModel() + L"]");
}

std::wstring AIChatDlg::GetCurrentEditorSelection()
{
    extern NppData nppData;

    int currentView = 0;
    SendMessage(m_hNpp, NPPM_GETCURRENTSCINTILLA, 0, (LPARAM)&currentView);
    HWND hScintilla = (currentView == 0) ? nppData._scintillaMainHandle : nppData._scintillaSecondHandle;

    int selStart = (int)SendMessage(hScintilla, SCI_GETSELECTIONSTART, 0, 0);
    int selEnd = (int)SendMessage(hScintilla, SCI_GETSELECTIONEND, 0, 0);

    if (selStart == selEnd)
        return m_selectedText;

    int textLen = selEnd - selStart;
    std::vector<char> text(textLen + 1);

    Sci_TextRangeFull tr;
    tr.chrg.cpMin = selStart;
    tr.chrg.cpMax = selEnd;
    tr.lpstrText = text.data();
    SendMessage(hScintilla, SCI_GETTEXTRANGEFULL, 0, (LPARAM)&tr);

    std::string utf8Text(text.data());
    return Utf8ToWide(utf8Text);
}

static std::shared_ptr<const std::string> EncodeImageDataUrl(const std::string& bytes, const char* mimeType)
{
    const auto* data = reinterpret_cast<const BYTE*>(bytes.data());
    const DWORD size = static_cast<DWORD>(bytes.size());
    constexpr DWORD flags = CRYPT_STRING_BASE64 | CRYPT_STRING_NOCRLF;
    DWORD encodedSize = 0;
    if (!CryptBinaryToStringA(data, size, flags, nullptr, &encodedSize))
        return {};

    std::string encoded(encodedSize, '\0');
    if (!CryptBinaryToStringA(data, size, flags, encoded.data(), &encodedSize))
        return {};

    encoded.resize(encodedSize);
    return std::make_shared<const std::string>(std::string("data:") + mimeType + ";base64," + encoded);
}

static std::shared_ptr<const std::string> LoadImageDataUrl(const std::filesystem::path& path,
                                                         std::wstring& error)
{
    std::ifstream file(path, std::ios::binary | std::ios::ate);
    const auto size = file.tellg();
    if (size <= 0 || size > static_cast<std::streamoff>(MAX_IMAGE_BYTES))
    {
        error = L"Select a readable image up to 10 MB.";
        return {};
    }

    std::string bytes(static_cast<size_t>(size), '\0');
    file.seekg(0);
    if (!file.read(bytes.data(), static_cast<std::streamsize>(size)))
    {
        error = L"Could not read the image.";
        return {};
    }

    const char* mimeType;
    if (bytes.compare(0, sizeof(PNG_SIGNATURE) - 1, PNG_SIGNATURE) == 0)
        mimeType = "image/png";
    else if (bytes.compare(0, 3, "\xff\xd8\xff") == 0)
        mimeType = "image/jpeg";
    else
    {
        error = L"Select a PNG or JPEG image.";
        return {};
    }

    auto image = EncodeImageDataUrl(bytes, mimeType);
    if (!image)
        error = L"Could not encode the image.";
    return image;
}

static HRESULT EncodeBitmapAsPng(HBITMAP bitmap, std::string& bytes)
{
    using Microsoft::WRL::ComPtr;
    ComPtr<IWICImagingFactory> factory;
    ComPtr<IWICBitmap> source;
    ComPtr<IStream> stream;
    ComPtr<IWICBitmapEncoder> encoder;
    ComPtr<IWICBitmapFrameEncode> frame;
    WICPixelFormatGUID pixelFormat = GUID_WICPixelFormat24bppBGR;
    if (FAILED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER,
                               IID_PPV_ARGS(factory.GetAddressOf()))) ||
        FAILED(factory->CreateBitmapFromHBITMAP(bitmap, nullptr, WICBitmapIgnoreAlpha, source.GetAddressOf())) ||
        FAILED(CreateStreamOnHGlobal(nullptr, TRUE, stream.GetAddressOf())) ||
        FAILED(factory->CreateEncoder(GUID_ContainerFormatPng, nullptr, encoder.GetAddressOf())) ||
        FAILED(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache)) ||
        FAILED(encoder->CreateNewFrame(frame.GetAddressOf(), nullptr)) ||
        FAILED(frame->Initialize(nullptr)) ||
        FAILED(frame->SetPixelFormat(&pixelFormat)) ||
        FAILED(frame->WriteSource(source.Get(), nullptr)) ||
        FAILED(frame->Commit()) || FAILED(encoder->Commit()))
        return E_FAIL;

    STATSTG stat{};
    if (FAILED(stream->Stat(&stat, STATFLAG_NONAME)))
        return E_FAIL;
    if (stat.cbSize.QuadPart > MAX_IMAGE_BYTES)
        return HRESULT_FROM_WIN32(ERROR_FILE_TOO_LARGE);

    bytes.resize(static_cast<size_t>(stat.cbSize.QuadPart));
    LARGE_INTEGER start{};
    ULONG read = 0;
    if (FAILED(stream->Seek(start, STREAM_SEEK_SET, nullptr)) ||
        FAILED(stream->Read(bytes.data(), static_cast<ULONG>(bytes.size()), &read)) || read != bytes.size())
        return E_FAIL;
    return S_OK;
}

static HRESULT ReadClipboardPng(UINT pngFormat, std::string& bytes)
{
    if (pngFormat)
    {
        HGLOBAL png = GetClipboardData(pngFormat);
        const SIZE_T size = GlobalSize(png);
        if (size > MAX_IMAGE_BYTES)
            return HRESULT_FROM_WIN32(ERROR_FILE_TOO_LARGE);
        if (size >= sizeof(PNG_SIGNATURE) - 1)
        {
            const auto* data = static_cast<const char*>(GlobalLock(png));
            if (data)
            {
                if (memcmp(data, PNG_SIGNATURE, sizeof(PNG_SIGNATURE) - 1) == 0)
                    bytes.assign(data, size);
                GlobalUnlock(png);
                if (!bytes.empty())
                    return S_OK;
            }
        }
    }

    const HBITMAP bitmap = static_cast<HBITMAP>(GetClipboardData(CF_BITMAP));
    if (!bitmap)
        return E_FAIL;

    const HRESULT initialized = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    if (FAILED(initialized) && initialized != RPC_E_CHANGED_MODE)
        return initialized;
    const HRESULT result = EncodeBitmapAsPng(bitmap, bytes);
    if (SUCCEEDED(initialized))
        CoUninitialize();
    return result;
}

bool AIChatDlg::TryPasteImage()
{
    static const UINT pngFormat = RegisterClipboardFormatW(L"PNG");
    if (!IsClipboardFormatAvailable(pngFormat) && !IsClipboardFormatAvailable(CF_BITMAP))
        return false;
    if (m_streaming)
    {
        SetStatus(L"Wait for the current response before attaching images.");
        return true;
    }
    if (m_imageDataUrls.size() >= MAX_CHAT_IMAGES)
    {
        SetStatus(L"Select up to 3 images.");
        return true;
    }
    if (!OpenClipboard(m_hWnd))
    {
        SetStatus(L"Could not open the clipboard.");
        return true;
    }

    std::string bytes;
    const HRESULT result = ReadClipboardPng(pngFormat, bytes);
    CloseClipboard();
    if (FAILED(result))
    {
        SetStatus(result == HRESULT_FROM_WIN32(ERROR_FILE_TOO_LARGE)
            ? L"Select a readable image up to 10 MB." : L"Could not read the clipboard image.");
        return true;
    }

    auto image = EncodeImageDataUrl(bytes, "image/png");
    if (!image)
    {
        SetStatus(L"Could not encode the image.");
        return true;
    }

    m_imageNames.push_back(L"Clipboard image.png");
    m_imageDataUrls.push_back(std::move(image));
    UpdateImageStatus();
    return true;
}

void AIChatDlg::OnImage()
{
    if (m_streaming)
        return;

    if (!m_imageDataUrls.empty())
    {
        const bool multiple = m_imageDataUrls.size() > 1;
        ClearImages();
        SetStatus(multiple ? L"Images removed." : L"Image removed.");
        return;
    }

    wchar_t filename[32768]{};
    OPENFILENAMEW dialog{};
    dialog.lStructSize = sizeof(dialog);
    dialog.hwndOwner = m_hWnd;
    dialog.lpstrTitle = L"Attach up to 3 images";
    dialog.lpstrFilter = L"Images (*.png;*.jpg;*.jpeg)\0*.png;*.jpg;*.jpeg\0";
    dialog.lpstrFile = filename;
    dialog.nMaxFile = ARRAYSIZE(filename);
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR |
                   OFN_EXPLORER | OFN_ALLOWMULTISELECT;
    if (!GetOpenFileNameW(&dialog))
    {
        const DWORD error = CommDlgExtendedError();
        if (error == FNERR_BUFFERTOOSMALL)
            SetStatus(L"Select up to 3 images.");
        else if (error)
            SetStatus(L"Could not open the image picker.");
        return;
    }

    std::vector<std::filesystem::path> paths;
    if (dialog.nFileOffset > wcslen(filename))
    {
        const std::filesystem::path directory(filename);
        for (const wchar_t* name = filename + dialog.nFileOffset; *name; name += wcslen(name) + 1)
        {
            if (paths.size() == MAX_CHAT_IMAGES)
            {
                SetStatus(L"Select up to 3 images.");
                return;
            }
            paths.push_back(directory / name);
        }
    }
    else
    {
        paths.emplace_back(filename);
    }

    std::vector<std::wstring> names;
    std::vector<std::shared_ptr<const std::string>> images;
    for (const auto& path : paths)
    {
        std::wstring error;
        auto image = LoadImageDataUrl(path, error);
        if (!image)
        {
            SetStatus(paths.size() == 1 ? error : path.filename().wstring() + L"\n" + error);
            return;
        }
        names.push_back(path.filename().wstring());
        images.push_back(std::move(image));
    }
    m_imageNames = std::move(names);
    m_imageDataUrls = std::move(images);
    UpdateImageStatus();
}

void AIChatDlg::UpdateImageStatus()
{
    SetWindowTextW(m_hImageBtn, L"&Remove");
    SetStatus(m_imageNames.size() == 1 ? L"Attached: " + m_imageNames.front()
              : std::to_wstring(m_imageNames.size()) + L" images attached.");
}

void AIChatDlg::ClearImages()
{
    m_imageDataUrls.clear();
    m_imageNames.clear();
    SetWindowTextW(m_hImageBtn, L"Add I&mage");
}

void AIChatDlg::OnSend()
{
    if (m_streaming)
        return;

    int len = GetWindowTextLengthW(m_hInputEdit);
    if (len == 0 && m_selectedText.empty() && m_imageDataUrls.empty())
    {
        std::wstring currentSel = GetCurrentEditorSelection();
        if (currentSel.empty())
            return;
    }

    std::wstring input;
    if (len > 0)
    {
        input.resize(len + 1);
        GetWindowTextW(m_hInputEdit, &input[0], len + 1);
        input.resize(len);
        SetWindowTextW(m_hInputEdit, L"");
    }

    std::wstring context = GetCurrentEditorSelection();
    std::wstring apiInput = input;
    if (!context.empty())
    {
        if (!apiInput.empty())
            apiInput = L"[Code context]:\n```\n" + context + L"\n```\n\n" + apiInput;
        else
            apiInput = L"Please analyze this code:\n```\n" + context + L"\n```";
        m_selectedText.clear();
    }

    const bool hasImages = !m_imageDataUrls.empty();
    if (!apiInput.empty() || hasImages)
    {
        ChatMessage userMsg;
        userMsg.role = "user";
        userMsg.imageDataUrls = std::move(m_imageDataUrls);
        if (!apiInput.empty())
        {
            int wlen = (int)apiInput.size();
            int ulen = WideCharToMultiByte(CP_UTF8, 0, apiInput.c_str(), wlen, nullptr, 0, nullptr, nullptr);
            userMsg.content.resize(ulen);
            WideCharToMultiByte(CP_UTF8, 0, apiInput.c_str(), wlen, userMsg.content.data(), ulen, nullptr, nullptr);
        }
        m_messages.push_back(userMsg);

        if (input.empty() && !context.empty())
            input = L"*(Code selection sent as context)*";
        if (hasImages)
        {
            if (!input.empty())
                input += L"\n\n";
            for (size_t i = 0; i < m_imageNames.size(); ++i)
            {
                if (i > 0)
                    input += L"\n";
                input += L"Image: " + m_imageNames[i];
            }
            ClearImages();
        }
        AppendChatMessage(L"You", input);
        UpdateWindow(m_hChatList);
    }

    EnableWindow(m_hSendBtn, FALSE);
    EnableWindow(m_hInsertBtn, FALSE);
    EnableWindow(m_hImageBtn, FALSE);
    if (hasImages)
        EnableWindow(m_hClearBtn, FALSE);

    BubbleItem placeholder;
    placeholder.role = L"Claude";
    placeholder.content = L"";
    m_bubbles.push_back(placeholder);
    m_streamItemIndex = (int)m_bubbles.size() - 1;
    RefreshChat(m_streamItemIndex, true);

    StartThinking(m_httpClient.GetModel());
    UpdateWindow(m_hChatList);

    m_streaming = true;
    m_streamBuffer.clear();
    m_pendingError.clear();
    m_hasResponse = false;

    std::vector<ChatMessage> apiMessages;
    std::wstring sysPrompt = m_httpClient.GetSystemPrompt();
    if (!sysPrompt.empty())
    {
        ChatMessage sys;
        sys.role = "system";
        int slen = (int)sysPrompt.size();
        int ulen = WideCharToMultiByte(CP_UTF8, 0, sysPrompt.c_str(), slen, nullptr, 0, nullptr, nullptr);
        sys.content.resize(ulen);
        WideCharToMultiByte(CP_UTF8, 0, sysPrompt.c_str(), slen, &sys.content[0], ulen, nullptr, nullptr);
        apiMessages.push_back(sys);
    }
    apiMessages.insert(apiMessages.end(), m_messages.begin(), m_messages.end());

    ChatRequest* req = new ChatRequest;
    req->messages = std::move(apiMessages);
    req->endpoint = m_httpClient.GetEndpoint();
    req->apiKey = m_httpClient.GetApiKey();
    req->model = m_httpClient.GetModel();
    req->systemPrompt = m_httpClient.GetSystemPrompt();
    req->temperature = m_httpClient.GetTemperature();
    req->maxTokens = m_httpClient.GetMaxTokens();
    req->hWnd = m_hWnd;

    unsigned threadId;
    HANDLE hThread = (HANDLE)_beginthreadex(nullptr, 0, ChatThreadProc, req, 0, &threadId);
    if (hThread)
        CloseHandle(hThread);
    else
    {
        delete req;
        OnChatDone(false, "Error: Failed to start the request.");
    }
}

unsigned __stdcall AIChatDlg::ChatThreadProc(void* lpParam)
{
    std::unique_ptr<ChatRequest> req(static_cast<ChatRequest*>(lpParam));

    try
    {
        HttpClient client;
        client.SetEndpoint(req->endpoint);
        client.SetApiKey(req->apiKey);
        client.SetModel(req->model);
        client.SetSystemPrompt(req->systemPrompt);
        client.SetTemperature(req->temperature);
        client.SetMaxTokens(req->maxTokens);

        client.SendChat(req->messages,
            [hWnd = req->hWnd, &client](const std::string& content, bool done)
        {
            auto* data = content.empty() ? nullptr : new (std::nothrow) std::string(content);
            if (done || data)
            {
                if (!PostMessage(hWnd, done ? WM_CHAT_DONE : WM_CHAT_STREAM,
                    done && client.WasTruncated() ? 1 : 0, (LPARAM)data))
                    delete data;
            }
        });
    }
    catch (...)
    {
        PostMessage(req->hWnd, WM_CHAT_DONE, 0, 0);
    }

    return 0;
}

void AIChatDlg::OnChatStream(const std::string& content)
{
    if (!m_streaming || m_streamItemIndex < 0 || m_streamItemIndex >= (int)m_bubbles.size())
        return;

    if (m_thinking)
        StopThinking();

    try
    {
        m_streamBuffer += content;
        m_bubbles[m_streamItemIndex].content = Utf8ToWide(m_streamBuffer);
        RefreshChat(m_streamItemIndex);
    }
    catch (...)
    {
    }
}

void AIChatDlg::OnChatDone(bool truncated, const std::string& error)
{
    if (m_streamItemIndex == -1) return;

    StopThinking();

    if (!m_streamBuffer.empty())
    {
        ChatMessage asstMsg;
        asstMsg.role = "assistant";
        asstMsg.content = m_streamBuffer;
        m_messages.push_back(asstMsg);
        m_hasResponse = true;

        if (truncated)
        {
            std::wstring warn = L"\n\n*⚠ Response truncated (max_tokens limit reached). Increase in Config or split your request.*";
            m_bubbles[m_streamItemIndex].content += warn;
        }
    }
    else if (m_streamItemIndex >= 0 && m_streamItemIndex < (int)m_bubbles.size())
    {
        if (!error.empty())
        {
            m_bubbles[m_streamItemIndex].content = Utf8ToWide(error);
        }
        else
        {
            m_bubbles[m_streamItemIndex].content = L"[Connection error or empty response]";
        }
        if (!m_messages.empty() && !m_messages.back().imageDataUrls.empty())
            m_messages.pop_back();
    }

    RefreshChat(m_streamItemIndex);

    m_streamBuffer.clear();
    m_streaming = false;
    m_streamItemIndex = -1;
    EnableWindow(m_hSendBtn, TRUE);
    EnableWindow(m_hInsertBtn, m_hasResponse);
    EnableWindow(m_hImageBtn, TRUE);
    EnableWindow(m_hClearBtn, TRUE);
    SetStatus(m_hasResponse ? L"Ready." : L"Request failed.");
}

void AIChatDlg::OnInsert()
{
    extern NppData nppData;

    std::string lastResponse;
    for (auto it = m_messages.rbegin(); it != m_messages.rend(); ++it)
    {
        if (it->role == "assistant")
        {
            lastResponse = it->content;
            break;
        }
    }

    if (lastResponse.empty())
    {
        SetStatus(L"No AI response to insert.");
        return;
    }

    int currentView = 0;
    SendMessage(m_hNpp, NPPM_GETCURRENTSCINTILLA, 0, (LPARAM)&currentView);
    HWND hScintilla = (currentView == 0) ? nppData._scintillaMainHandle : nppData._scintillaSecondHandle;

    SendMessage(hScintilla, SCI_REPLACESEL, TRUE, (LPARAM)lastResponse.c_str());

    SetStatus(L"Response inserted at cursor.");
}

void AIChatDlg::OnClear()
{
    if (m_streaming && !IsWindowEnabled(m_hClearBtn))
        return;

    m_messages.clear();
    m_bubbles.clear();
    m_streamBuffer.clear();
    m_streaming = false;
    m_streamItemIndex = -1;
    ClearImages();
    RefreshChat(0);
    SetStatus(L"Chat cleared.");
    EnableWindow(m_hSendBtn, TRUE);
    EnableWindow(m_hInsertBtn, FALSE);
    EnableWindow(m_hImageBtn, TRUE);
}

void AIChatDlg::AppendChatMessage(const std::wstring& role, const std::wstring& content)
{
    BubbleItem item;
    item.role = role;
    item.content = content;
    m_bubbles.push_back(item);

    RefreshChat(m_bubbles.size() - 1, true);
}

void AIChatDlg::SetStatus(const std::wstring& text)
{
    SetWindowTextW(m_hStatusText, text.c_str());
}

void AIChatDlg::UpdateDarkMode()
{
    m_darkMode = (BOOL)SendMessage(m_hNpp, NPPM_ISDARKMODEENABLED, 0, 0) != 0;
    if (m_darkMode)
    {
        SendMessage(m_hNpp, NPPM_DARKMODESUBCLASSANDTHEME, 0x0000000B, (LPARAM)m_hWnd);
    }
    if (m_hChatList)
        InvalidateRect(m_hChatList, nullptr, TRUE);
}

LRESULT CALLBACK AIChatDlg::ChatViewProc(HWND hwnd, UINT msg, WPARAM wParam, LPARAM lParam,
                                        UINT_PTR, DWORD_PTR data)
{
    auto* chat = reinterpret_cast<AIChatDlg*>(data);
    RECT client{};
    GetClientRect(hwnd, &client);
    switch (msg)
    {
    case WM_ERASEBKGND:
        return 1;
    case WM_PAINT:
    {
        PAINTSTRUCT paint;
        HDC hdc = BeginPaint(hwnd, &paint);
        chat->PaintChat(hdc, client);
        EndPaint(hwnd, &paint);
        return 0;
    }
    case WM_PRINTCLIENT:
        chat->PaintChat(reinterpret_cast<HDC>(wParam), client);
        return 0;
    case WM_VSCROLL:
    {
        int position = chat->m_scrollPosition;
        switch (LOWORD(wParam))
        {
        case SB_LINEUP: position -= 24; break;
        case SB_LINEDOWN: position += 24; break;
        case SB_PAGEUP: position -= client.bottom; break;
        case SB_PAGEDOWN: position += client.bottom; break;
        case SB_TOP: position = 0; break;
        case SB_BOTTOM: position = chat->m_scrollLimit; break;
        case SB_THUMBTRACK:
        case SB_THUMBPOSITION:
        {
            SCROLLINFO info{sizeof(info), SIF_TRACKPOS};
            if (GetScrollInfo(hwnd, SB_VERT, &info))
                position = info.nTrackPos;
            break;
        }
        }
        chat->ScrollChat(position);
        return 0;
    }
    case WM_MOUSEWHEEL:
    {
        UINT lines = 3;
        SystemParametersInfo(SPI_GETWHEELSCROLLLINES, 0, &lines, 0);
        const int step = lines == WHEEL_PAGESCROLL ? client.bottom : 20 * static_cast<int>(lines);
        chat->ScrollChat(chat->m_scrollPosition - GET_WHEEL_DELTA_WPARAM(wParam) * step / WHEEL_DELTA);
        return 0;
    }
    case WM_LBUTTONDOWN:
        SetFocus(hwnd);
        return 0;
    case WM_LBUTTONDBLCLK:
        chat->OpenMessage(chat->BubbleAt(GET_Y_LPARAM(lParam)));
        return 0;
    case WM_GETDLGCODE:
        return DLGC_WANTARROWS;
    case WM_KEYDOWN:
        if (wParam == VK_UP || wParam == VK_DOWN)
            SendMessage(hwnd, WM_VSCROLL, wParam == VK_UP ? SB_LINEUP : SB_LINEDOWN, 0);
        break;
    }
    return DefSubclassProc(hwnd, msg, wParam, lParam);
}

void AIChatDlg::RefreshChat(size_t firstChanged, bool followEnd)
{
    const bool atEnd = followEnd || m_scrollPosition == m_scrollLimit;
    RECT client{};
    GetClientRect(m_hChatList, &client);
    m_bubbleBottoms.resize(m_bubbles.size());
    HDC hdc = GetDC(m_hChatList);
    HFONT font = (HFONT)SendMessage(m_hWnd, WM_GETFONT, 0, 0);
    HGDIOBJ previousFont = SelectObject(hdc, font);
    int bottom = firstChanged ? m_bubbleBottoms[firstChanged - 1] : 0;
    for (size_t index = firstChanged; index < m_bubbles.size(); ++index)
    {
        bottom += CalcBubbleHeight(hdc, m_bubbles[index], client.right);
        m_bubbleBottoms[index] = bottom;
    }
    SelectObject(hdc, previousFont);
    ReleaseDC(m_hChatList, hdc);

    m_scrollLimit = (std::max)(0L, bottom - client.bottom);
    m_scrollPosition = atEnd ? m_scrollLimit : std::clamp(m_scrollPosition, 0, m_scrollLimit);
    SCROLLINFO info{sizeof(info), SIF_RANGE | SIF_PAGE | SIF_POS | SIF_DISABLENOSCROLL};
    info.nMax = (std::max)(0, bottom - 1);
    info.nPage = (std::max)(1L, client.bottom);
    info.nPos = m_scrollPosition;
    SetScrollInfo(m_hChatList, SB_VERT, &info, TRUE);
    InvalidateRect(m_hChatList, nullptr, FALSE);
}

void AIChatDlg::ScrollChat(int position)
{
    position = std::clamp(position, 0, m_scrollLimit);
    if (position == m_scrollPosition)
        return;
    m_scrollPosition = position;
    SetScrollPos(m_hChatList, SB_VERT, position, TRUE);
    InvalidateRect(m_hChatList, nullptr, FALSE);
}

int AIChatDlg::BubbleAt(int y) const
{
    if (y < 0)
        return -1;
    auto item = std::upper_bound(m_bubbleBottoms.begin(), m_bubbleBottoms.end(), y + m_scrollPosition);
    return item == m_bubbleBottoms.end() ? -1 : static_cast<int>(item - m_bubbleBottoms.begin());
}

void AIChatDlg::OpenMessage(int index)
{
    if (index < 0 || m_bubbles[index].content.empty())
        return;
    std::wstring text = m_bubbles[index].content;
    DialogBoxParam(m_hInst, MAKEINTRESOURCE(IDD_VIEWMSG_DIALOG), m_hWnd,
        [](HWND hDlg, UINT msg, WPARAM wParam, LPARAM lParam) -> INT_PTR
        {
            if (msg == WM_INITDIALOG)
            {
                const auto* message = reinterpret_cast<const wchar_t*>(lParam);
                std::wstring title(message, (std::min)(40, (int)wcslen(message)));
                SetWindowTextW(hDlg, title.c_str());
                SetWindowTextW(GetDlgItem(hDlg, IDC_VIEWMSG_TEXT), message);
                return TRUE;
            }
            if (msg == WM_COMMAND && (LOWORD(wParam) == IDOK || LOWORD(wParam) == IDCANCEL))
            {
                EndDialog(hDlg, LOWORD(wParam));
                return TRUE;
            }
            return FALSE;
        }, reinterpret_cast<LPARAM>(text.c_str()));
}

void AIChatDlg::PaintChat(HDC hdc, const RECT& client)
{
    if (client.right <= 0 || client.bottom <= 0)
        return;
    HDC buffer = CreateCompatibleDC(hdc);
    HBITMAP bitmap = buffer ? CreateCompatibleBitmap(hdc, client.right, client.bottom) : nullptr;
    HGDIOBJ previous = bitmap ? SelectObject(buffer, bitmap) : nullptr;
    HDC target = previous ? buffer : hdc;
    HBRUSH background = CreateSolidBrush(m_darkMode ? DarkBg() : LightBg());
    FillRect(target, &client, background);
    DeleteObject(background);

    int first = BubbleAt(0);
    for (int i = first; i >= 0 && i < static_cast<int>(m_bubbles.size()); ++i)
    {
        const int top = i ? m_bubbleBottoms[i - 1] : 0;
        RECT bubble{0, top - m_scrollPosition, client.right, m_bubbleBottoms[i] - m_scrollPosition};
        if (bubble.top >= client.bottom)
            break;
        DrawBubble(target, bubble, m_bubbles[i].role, m_bubbles[i].content, m_darkMode);
    }
    if (previous)
    {
        BitBlt(hdc, 0, 0, client.right, client.bottom, buffer, 0, 0, SRCCOPY);
        SelectObject(buffer, previous);
    }
    if (bitmap) DeleteObject(bitmap);
    if (buffer) DeleteDC(buffer);
}

int AIChatDlg::CalcBubbleHeight(HDC hdc, const BubbleItem& item, int width)
{
    RECT text{0, 0, (std::max)(1, width - 2 * (BUBBLE_MARGIN + BUBBLE_PAD_X)), 0};
    int height;
    if (item.role == L"You" || item.role == L"User")
    {
        height = DrawTextW(hdc, item.content.c_str(), (int)item.content.size(), &text,
            DT_CALCRECT | DT_WORDBREAK | DT_LEFT | DT_NOPREFIX);
    }
    else
    {
        height = LayoutChatMarkdown(hdc, text, item.content, m_darkMode, false);
    }
    return (std::max)(50, height + 2 * (BUBBLE_PAD_Y + 4));
}

void AIChatDlg::DrawBubble(HDC hdc, const RECT& rect, const std::wstring& role,
                            const std::wstring& text, bool dark)
{
    COLORREF fillColor = (role == L"You" || role == L"User") ? UserFill(dark) : AsstFill(dark);
    COLORREF textColor = (role == L"You" || role == L"User") ? UserText(dark) : AsstText(dark);

    int bubbleL = rect.left + BUBBLE_MARGIN;
    int bubbleT = rect.top + 4;
    int bubbleR = rect.right - BUBBLE_MARGIN;
    int bubbleB = rect.bottom - 4;
    int bubbleW = bubbleR - bubbleL;
    int bubbleH = bubbleB - bubbleT;

    if (bubbleW <= 0 || bubbleH <= 0) return;

    HBRUSH fillBrush = CreateSolidBrush(fillColor);
    HPEN fillPen = CreatePen(PS_SOLID, 1, fillColor);
    HGDIOBJ oldBrush = SelectObject(hdc, fillBrush);
    HGDIOBJ oldPen = SelectObject(hdc, fillPen);

    RoundRect(hdc, bubbleL, bubbleT, bubbleR, bubbleB, BUBBLE_RADIUS * 2, BUBBLE_RADIUS * 2);

    SelectObject(hdc, oldBrush);
    SelectObject(hdc, oldPen);
    DeleteObject(fillBrush);
    DeleteObject(fillPen);

    if (!dark && role != L"You" && role != L"User")
    {
        HPEN borderPen = CreatePen(PS_SOLID, 1, AsstBorder(dark));
        HGDIOBJ oldPen2 = SelectObject(hdc, borderPen);
        HGDIOBJ oldBrush2 = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        RoundRect(hdc, bubbleL, bubbleT, bubbleR, bubbleB, BUBBLE_RADIUS * 2, BUBBLE_RADIUS * 2);
        SelectObject(hdc, oldPen2);
        SelectObject(hdc, oldBrush2);
        DeleteObject(borderPen);
    }

    SetBkMode(hdc, TRANSPARENT);
    HFONT hFont = (HFONT)SendMessage(m_hWnd, WM_GETFONT, 0, 0);
    HFONT hOldFont = (HFONT)SelectObject(hdc, hFont);

    RECT textRect;
    textRect.left = bubbleL + BUBBLE_PAD_X;
    textRect.top = bubbleT + BUBBLE_PAD_Y;
    textRect.right = bubbleR - BUBBLE_PAD_X;
    textRect.bottom = bubbleB - BUBBLE_PAD_Y;

    SetTextColor(hdc, textColor);
    if (role == L"You" || role == L"User")
        DrawTextW(hdc, text.c_str(), (int)text.size(), &textRect, DT_WORDBREAK | DT_LEFT | DT_NOPREFIX);
    else
        LayoutChatMarkdown(hdc, textRect, text, dark, true);

    SelectObject(hdc, hOldFont);
}
