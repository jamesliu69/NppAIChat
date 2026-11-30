#pragma once

#include <windows.h>
#include <algorithm>
#include <string>
#include <utility>
#include <vector>

namespace ChatMarkdownDetail
{
    struct Run
    {
        std::wstring text;
        bool bold = false;
        bool code = false;
        int width = 0;
    };
    struct Line { std::vector<Run> runs; int indent = 0; bool code = false; bool heading = false; };

    inline HFONT MakeFont(HDC hdc, bool bold, bool code, bool heading)
    {
        LOGFONTW lf{};
        GetObjectW(GetCurrentObject(hdc, OBJ_FONT), sizeof(lf), &lf);
        if (bold || heading) lf.lfWeight = FW_BOLD;
        if (heading && lf.lfHeight < 0) lf.lfHeight -= 2;
        if (code) { wcscpy_s(lf.lfFaceName, L"Consolas"); lf.lfPitchAndFamily = FIXED_PITCH | FF_MODERN; }
        return CreateFontIndirectW(&lf);
    }

    struct Fonts
    {
        HDC hdc;
        HFONT base;
        HFONT variants[8]{};

        explicit Fonts(HDC dc) : hdc(dc), base((HFONT)GetCurrentObject(dc, OBJ_FONT)) {}
        ~Fonts()
        {
            SelectObject(hdc, base);
            for (HFONT font : variants)
                if (font) DeleteObject(font);
        }

        void Select(bool bold, bool code, bool heading)
        {
            int index = bold | (code << 1) | (heading << 2);
            SelectObject(hdc, base);
            if (index != 0)
            {
                HFONT& font = variants[index];
                if (!font) font = MakeFont(hdc, bold, code, heading);
                if (font) SelectObject(hdc, font);
            }
        }

        int Measure(const wchar_t* text, size_t count, bool bold, bool code, bool heading)
        {
            Select(bold, code, heading);
            SIZE size{};
            GetTextExtentPoint32W(hdc, text, static_cast<int>(count), &size);
            return size.cx;
        }

        int LineHeight(bool code, bool heading)
        {
            Select(false, code, heading);
            TEXTMETRICW metrics{};
            GetTextMetricsW(hdc, &metrics);
            return metrics.tmHeight + metrics.tmExternalLeading;
        }
    };

    inline size_t CharacterSize(wchar_t ch, size_t remaining)
    {
        return ch >= 0xD800 && ch <= 0xDBFF && remaining > 1 ? 2 : 1;
    }

    inline bool IsSpace(wchar_t ch) { return ch == L' ' || ch == L'\t'; }

}

inline int LayoutChatMarkdown(HDC hdc, RECT textRect, const std::wstring& text, bool darkMode, bool draw)
{
    using namespace ChatMarkdownDetail;
    const int saved = SaveDC(hdc);
    const COLORREF baseColor = GetTextColor(hdc);
    const int maxWidth = (std::max)(1L, textRect.right - textRect.left);
    std::vector<Line> lines;
    Fonts fonts(hdc);
    bool inCode = false;
    size_t pos = 0;

    while (pos <= text.size())
    {
        size_t end = text.find(L'\n', pos);
        if (end == std::wstring::npos) end = text.size();
        std::wstring s = text.substr(pos, end - pos);
        if (!s.empty() && s.back() == L'\r') s.pop_back();
        pos = end + 1;
        if (s.rfind(L"```", 0) == 0) { inCode = !inCode; if (end == text.size()) break; continue; }

        Line line; line.code = inCode;
        bool headingLine = false;
        if (!inCode && !s.empty() && s[0] == L'#')
        {
            size_t n = 0; while (n < s.size() && s[n] == L'#' && n < 6) ++n;
            if (n < s.size() && s[n] == L' ') { line.heading = headingLine = true; s.erase(0, n + 1); }
        }
        std::wstring prefix;
        if (!inCode && s.size() >= 2 && (s[0] == L'-' || s[0] == L'*' || s[0] == L'+') && s[1] == L' ')
        { prefix = L"\u2022  "; s.erase(0, 2); }
        else if (!inCode)
        {
            size_t n = 0; while (n < s.size() && s[n] >= L'0' && s[n] <= L'9') ++n;
            if (n && n + 1 < s.size() && s[n] == L'.' && s[n + 1] == L' ')
            { prefix = s.substr(0, n + 1) + L"  "; s.erase(0, n + 2); }
        }
        int continuationIndent = 0;
        int width = 0;
        if (!prefix.empty())
        {
            continuationIndent = fonts.Measure(prefix.data(), prefix.size(), false, false, line.heading);
            line.runs.push_back({prefix, false, false, continuationIndent});
            width = continuationIndent;
        }
        auto wrap = [&] {
            lines.push_back(std::move(line));
            line = Line{};
            line.code = inCode;
            line.heading = headingLine;
            line.indent = continuationIndent;
            width = continuationIndent;
        };

        std::vector<Run> segments;
        wchar_t boldMarker = 0;
        bool code = false;
        for (size_t i = 0; i < s.size();)
        {
            if (!inCode && s[i] == L'`' && (code || s.find(L'`', i + 1) != std::wstring::npos))
            {
                code = !code;
                ++i;
                continue;
            }
            if (!inCode && !code && i + 1 < s.size() && (s[i] == L'*' || s[i] == L'_') && s[i] == s[i + 1])
            {
                if (boldMarker == s[i] || (!boldMarker && s.find(s.substr(i, 2), i + 2) != std::wstring::npos))
                {
                    boldMarker = boldMarker ? 0 : s[i];
                    i += 2;
                    continue;
                }
            }
            const bool bold = boldMarker != 0;
            if (segments.empty() || segments.back().bold != bold || segments.back().code != code)
                segments.push_back({L"", bold, code});
            if (s[i] == L'\t') segments.back().text += L"    ";
            else segments.back().text += s[i];
            ++i;
        }
        for (const auto& segment : segments)
        {
            const auto& value = segment.text;
            for (size_t i = 0; i < value.size();)
            {
                const bool space = IsSpace(value[i]);
                size_t count = CharacterSize(value[i], value.size() - i);
                if (value[i] < 0x2E80)
                    while (i + count < value.size() && value[i + count] < 0x2E80 &&
                           IsSpace(value[i + count]) == space) ++count;
                int tokenWidth = fonts.Measure(value.data() + i, count, segment.bold, inCode || segment.code, line.heading);
                if (tokenWidth > maxWidth - continuationIndent && (!space || inCode))
                {
                    if (width >= maxWidth)
                        wrap();
                    int fit = 0;
                    SIZE size{};
                    GetTextExtentExPointW(hdc, value.data() + i, static_cast<int>(count),
                                          maxWidth - width, &fit, nullptr, &size);
                    if (fit > 0 && i + fit < value.size() && value[i + fit] >= 0xDC00 && value[i + fit] <= 0xDFFF)
                        --fit;
                    if (fit == 0 && width > continuationIndent)
                    {
                        wrap();
                        continue;
                    }
                    count = fit ? static_cast<size_t>(fit) : CharacterSize(value[i], value.size() - i);
                    tokenWidth = fonts.Measure(value.data() + i, count, segment.bold, inCode || segment.code, line.heading);
                }
                else if (width > continuationIndent && width + tokenWidth > maxWidth && (!space || inCode))
                {
                    wrap();
                }
                if (!space || inCode || (width > continuationIndent && width + tokenWidth <= maxWidth))
                {
                    line.runs.push_back({value.substr(i, count), segment.bold, segment.code, tokenWidth});
                    width += tokenWidth;
                }
                i += count;
            }
        }
        lines.push_back(line);
        if (end == text.size()) break;
    }

    const int bodyHeight = (std::max)(fonts.LineHeight(true, false), fonts.LineHeight(false, false));
    const int headingHeight = (std::max)(fonts.LineHeight(true, true), fonts.LineHeight(false, true));
    int y = textRect.top;
    for (size_t i = 0; i < lines.size(); ++i)
    {
        const Line& line = lines[i];
        if (!line.code && line.runs.empty())
        {
            y += bodyHeight / 2;
            continue;
        }
        const int h = line.heading ? headingHeight : bodyHeight;
        if (line.code && draw)
        {
            RECT bg{ textRect.left, y, textRect.right, y + h + 2 };
            HBRUSH brush = CreateSolidBrush(darkMode ? RGB(48, 52, 60) : RGB(238, 240, 243));
            FillRect(hdc, &bg, brush); DeleteObject(brush);
        }
        if (draw)
        {
            int x = textRect.left + line.indent;
            RECT clip{textRect.left, y, textRect.right, y + h + 2};
            for (const auto& run : line.runs)
            {
                bool mono = run.code || line.code;
                fonts.Select(run.bold, mono, line.heading);
                SetTextColor(hdc, mono ? (darkMode ? RGB(190, 210, 235) : RGB(75, 90, 115)) : baseColor);
                ExtTextOutW(hdc, x, y + (line.code ? 1 : 0), ETO_CLIPPED, &clip,
                            run.text.c_str(), static_cast<UINT>(run.text.size()), nullptr);
                x += run.width;
            }
        }
        y += h + (line.code ? 2 : (line.heading ? 3 : 0));
    }
    if (saved) RestoreDC(hdc, saved);
    return y - textRect.top;
}
