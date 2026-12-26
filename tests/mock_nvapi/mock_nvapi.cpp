// Stand-in nvapi64.dll for end-to-end tests on machines without an NVIDIA GPU (CI runners, Wine).
// Implements just the DRS calls VegaZero uses, with a settings database persisted to a text file
// so that separate processes see each other's saves. Never ship this.
//
// State file: %VEGAZERO_MOCK_NVAPI_STATE%, default C:\vegazero-mock-nvapi.txt. A missing file
// starts from a database with NVIDIA's "Lone Echo II" profile and one predefined value.

#include <windows.h>

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <cwchar>
#include <cwctype>
#include <map>
#include <sstream>
#include <string>
#include <vector>

#include <nvapi.h>
#include <nvapi_interface.h>

namespace {

struct Profile {
    std::wstring name;
    bool predefined = false;
    std::vector<std::wstring> apps;
    std::map<NvU32, NvU32> predefinedValues;
    std::map<NvU32, NvU32> userValues;
};
using Database = std::vector<Profile>;

Database g_session;
bool g_sessionOpen = false;

std::wstring statePath() {
    wchar_t buf[MAX_PATH];
    const DWORD n = GetEnvironmentVariableW(L"VEGAZERO_MOCK_NVAPI_STATE", buf, MAX_PATH);
    return n && n < MAX_PATH ? std::wstring(buf, n) : L"C:\\vegazero-mock-nvapi.txt";
}

Database defaultDatabase() {
    Profile global;
    global.name = L"Base Profile";
    global.predefined = true;
    Profile game;
    game.name = L"Lone Echo II";
    game.predefined = true;
    game.apps = {L"loneecho2.exe"};
    game.predefinedValues[0x00CE2691] = 0; // Texture filtering - Quality: Quality
    return {global, game};
}

std::string toUtf8(const std::wstring& w) {
    if (w.empty())
        return {};
    const int n = WideCharToMultiByte(CP_UTF8, 0, w.c_str(), static_cast<int>(w.size()), nullptr, 0, nullptr, nullptr);
    std::string s(static_cast<std::size_t>(n), '\0');
    WideCharToMultiByte(CP_UTF8, 0, w.c_str(), static_cast<int>(w.size()), s.data(), n, nullptr, nullptr);
    return s;
}

std::wstring fromUtf8(const std::string& s) {
    if (s.empty())
        return {};
    const int n = MultiByteToWideChar(CP_UTF8, 0, s.c_str(), static_cast<int>(s.size()), nullptr, 0);
    std::wstring w(static_cast<std::size_t>(n), L'\0');
    MultiByteToWideChar(CP_UTF8, 0, s.c_str(), static_cast<int>(s.size()), w.data(), n);
    return w;
}

// Format, one record per line: "profile\t<name>\t<0|1>", "app\t<exe>", "pre\t<id>\t<value>", "user\t<id>\t<value>".
bool readDatabase(const std::wstring& path, Database& db) {
    FILE* f = nullptr;
    if (_wfopen_s(&f, path.c_str(), L"rb") != 0 || !f)
        return false;
    std::string content;
    char buf[4096];
    std::size_t n;
    while ((n = std::fread(buf, 1, sizeof buf, f)) > 0)
        content.append(buf, n);
    std::fclose(f);

    db.clear();
    std::istringstream in(content);
    std::string line;
    while (std::getline(in, line)) {
        std::istringstream fields(line);
        std::string kind;
        std::getline(fields, kind, '\t');
        if (kind == "profile") {
            std::string name, predefined;
            std::getline(fields, name, '\t');
            std::getline(fields, predefined, '\t');
            db.push_back({fromUtf8(name), predefined == "1", {}, {}, {}});
        } else if (!db.empty() && kind == "app") {
            std::string exe;
            std::getline(fields, exe, '\t');
            db.back().apps.push_back(fromUtf8(exe));
        } else if (!db.empty() && (kind == "pre" || kind == "user")) {
            unsigned long id = 0, value = 0;
            fields >> std::hex >> id >> value;
            (kind == "pre" ? db.back().predefinedValues : db.back().userValues)[static_cast<NvU32>(id)] =
                static_cast<NvU32>(value);
        }
    }
    return true;
}

bool writeDatabase(const std::wstring& path, const Database& db) {
    std::ostringstream out;
    for (const auto& p : db) {
        out << "profile\t" << toUtf8(p.name) << '\t' << (p.predefined ? 1 : 0) << '\n';
        for (const auto& a : p.apps)
            out << "app\t" << toUtf8(a) << '\n';
        for (const auto& [id, v] : p.predefinedValues)
            out << "pre\t" << std::hex << id << '\t' << v << std::dec << '\n';
        for (const auto& [id, v] : p.userValues)
            out << "user\t" << std::hex << id << '\t' << v << std::dec << '\n';
    }
    FILE* f = nullptr;
    if (_wfopen_s(&f, path.c_str(), L"wb") != 0 || !f)
        return false;
    const std::string data = out.str();
    const bool ok = std::fwrite(data.data(), 1, data.size(), f) == data.size();
    return std::fclose(f) == 0 && ok;
}

std::wstring fromNv(const NvU16* s) {
    std::wstring w;
    for (std::size_t i = 0; i < NVAPI_UNICODE_STRING_MAX && s[i]; ++i)
        w.push_back(static_cast<wchar_t>(s[i]));
    return w;
}

void toNv(NvU16* dest, const std::wstring& src) {
    std::memset(dest, 0, sizeof(NvU16) * NVAPI_UNICODE_STRING_MAX);
    for (std::size_t i = 0; i < src.size() && i + 1 < NVAPI_UNICODE_STRING_MAX; ++i)
        dest[i] = static_cast<NvU16>(src[i]);
}

std::wstring lower(std::wstring s) {
    for (auto& c : s)
        c = static_cast<wchar_t>(std::towlower(c));
    return s;
}

std::wstring baseName(const std::wstring& path) {
    const auto slash = path.find_last_of(L"\\/");
    return slash == std::wstring::npos ? path : path.substr(slash + 1);
}

NvDRSSessionHandle sessionHandle() {
    return reinterpret_cast<NvDRSSessionHandle>(static_cast<std::uintptr_t>(0x5E55));
}

Profile* profileOf(NvDRSProfileHandle h) {
    const auto index = reinterpret_cast<std::uintptr_t>(h);
    if (!g_sessionOpen || index == 0 || index > g_session.size())
        return nullptr;
    return &g_session[index - 1];
}

NvDRSProfileHandle handleFor(std::size_t index) {
    return reinterpret_cast<NvDRSProfileHandle>(static_cast<std::uintptr_t>(index + 1));
}

// ---------------------------------------------------------------------------------------------

NvAPI_Status __cdecl Initialize() { return NVAPI_OK; }
NvAPI_Status __cdecl Unload() { return NVAPI_OK; }

NvAPI_Status __cdecl GetErrorMessage(NvAPI_Status nr, NvAPI_ShortString text) {
    std::snprintf(text, NVAPI_SHORT_STRING_MAX, "mock NVAPI status %d", static_cast<int>(nr));
    return NVAPI_OK;
}

NvAPI_Status __cdecl GetDriverAndBranchVersion(NvU32* version, NvAPI_ShortString branch) {
    *version = 58142;
    std::snprintf(branch, NVAPI_SHORT_STRING_MAX, "r580_mock");
    return NVAPI_OK;
}

NvAPI_Status __cdecl EnumPhysicalGPUs(NvPhysicalGpuHandle gpus[NVAPI_MAX_PHYSICAL_GPUS], NvU32* count) {
    gpus[0] = reinterpret_cast<NvPhysicalGpuHandle>(static_cast<std::uintptr_t>(0x6B0));
    *count = 1;
    return NVAPI_OK;
}

NvAPI_Status __cdecl GetFullName(NvPhysicalGpuHandle, NvAPI_ShortString name) {
    std::snprintf(name, NVAPI_SHORT_STRING_MAX, "Mock NVIDIA GPU");
    return NVAPI_OK;
}

NvAPI_Status __cdecl CreateSession(NvDRSSessionHandle* session) {
    if (g_sessionOpen)
        return NVAPI_ERROR;
    g_sessionOpen = true;
    g_session.clear();
    *session = sessionHandle();
    return NVAPI_OK;
}

NvAPI_Status __cdecl DestroySession(NvDRSSessionHandle session) {
    if (session != sessionHandle())
        return NVAPI_INVALID_ARGUMENT;
    g_sessionOpen = false;
    g_session.clear();
    return NVAPI_OK;
}

NvAPI_Status __cdecl LoadSettings(NvDRSSessionHandle) {
    if (!g_sessionOpen)
        return NVAPI_INVALID_ARGUMENT;
    if (!readDatabase(statePath(), g_session))
        g_session = defaultDatabase();
    return NVAPI_OK;
}

NvAPI_Status __cdecl SaveSettings(NvDRSSessionHandle) {
    if (!g_sessionOpen)
        return NVAPI_INVALID_ARGUMENT;
    if (GetEnvironmentVariableW(L"VEGAZERO_MOCK_NVAPI_DENY_SAVE", nullptr, 0))
        return NVAPI_INVALID_USER_PRIVILEGE;
    return writeDatabase(statePath(), g_session) ? NVAPI_OK : NVAPI_ERROR;
}

NvAPI_Status __cdecl LoadSettingsFromFile(NvDRSSessionHandle, NvAPI_UnicodeString file) {
    if (!g_sessionOpen)
        return NVAPI_INVALID_ARGUMENT;
    return readDatabase(fromNv(file), g_session) ? NVAPI_OK : NVAPI_ERROR;
}

NvAPI_Status __cdecl SaveSettingsToFile(NvDRSSessionHandle, NvAPI_UnicodeString file) {
    if (!g_sessionOpen)
        return NVAPI_INVALID_ARGUMENT;
    return writeDatabase(fromNv(file), g_session) ? NVAPI_OK : NVAPI_ERROR;
}

// nvapi.h: a fully qualified path always gives the profile the driver applies to that file, so one that lists the path
// wins over one that lists the bare name. A bare name that fits several profiles is ambiguous.
NvAPI_Status __cdecl FindApplicationByName(NvDRSSessionHandle, NvAPI_UnicodeString appName,
                                           NvDRSProfileHandle* profile, NVDRS_APPLICATION* app) {
    if (!g_sessionOpen || !app || app->version != NVDRS_APPLICATION_VER)
        return NVAPI_INCOMPATIBLE_STRUCT_VERSION;
    const auto normal = [](std::wstring s) {
        for (auto& c : s)
            c = c == L'\\' ? L'/' : static_cast<wchar_t>(std::towlower(c));
        return s;
    };
    const std::wstring wanted = normal(fromNv(appName));
    const std::wstring bare = baseName(wanted);
    std::vector<std::size_t> exact, byName;
    for (std::size_t i = 0; i < g_session.size(); ++i) {
        bool listsPath = false, listsName = false;
        for (const auto& a : g_session[i].apps) {
            const std::wstring listed = normal(a);
            listsPath = listsPath || listed == wanted;
            listsName = listsName || (wanted == bare ? baseName(listed) : listed) == bare;
        }
        if (listsPath)
            exact.push_back(i);
        if (listsName)
            byName.push_back(i);
    }
    if (wanted == bare && byName.size() > 1)
        return NVAPI_EXECUTABLE_PATH_IS_AMBIGUOUS;
    if (exact.empty() && byName.empty())
        return NVAPI_EXECUTABLE_NOT_FOUND;
    *profile = handleFor(exact.empty() ? byName.front() : exact.front());
    return NVAPI_OK;
}

// %VEGAZERO_MOCK_NVAPI_UNKNOWN_SETTING% (hex) is a setting this driver does not have.
NvAPI_Status __cdecl GetSettingNameFromId(NvU32 id, NvAPI_UnicodeString* name) {
    wchar_t unknown[16];
    const DWORD n = GetEnvironmentVariableW(L"VEGAZERO_MOCK_NVAPI_UNKNOWN_SETTING", unknown, 16);
    if (n && n < 16 && std::wcstoul(unknown, nullptr, 16) == id)
        return NVAPI_SETTING_NOT_FOUND;
    toNv(*name, L"mock setting");
    return NVAPI_OK;
}

NvAPI_Status __cdecl FindProfileByName(NvDRSSessionHandle, NvAPI_UnicodeString name, NvDRSProfileHandle* profile) {
    for (std::size_t i = 0; i < g_session.size(); ++i) {
        if (g_session[i].name == fromNv(name)) {
            *profile = handleFor(i);
            return NVAPI_OK;
        }
    }
    return NVAPI_PROFILE_NOT_FOUND;
}

NvAPI_Status __cdecl GetProfileInfo(NvDRSSessionHandle, NvDRSProfileHandle h, NVDRS_PROFILE* info) {
    Profile* p = profileOf(h);
    if (!p)
        return NVAPI_INVALID_HANDLE;
    if (info->version != NVDRS_PROFILE_VER)
        return NVAPI_INCOMPATIBLE_STRUCT_VERSION;
    toNv(info->profileName, p->name);
    info->isPredefined = p->predefined ? 1 : 0;
    info->numOfApps = static_cast<NvU32>(p->apps.size());
    info->numOfSettings = static_cast<NvU32>(p->predefinedValues.size() + p->userValues.size());
    return NVAPI_OK;
}

NvAPI_Status __cdecl CreateProfile(NvDRSSessionHandle, NVDRS_PROFILE* info, NvDRSProfileHandle* h) {
    if (!g_sessionOpen || info->version != NVDRS_PROFILE_VER)
        return NVAPI_INCOMPATIBLE_STRUCT_VERSION;
    const std::wstring name = fromNv(info->profileName);
    if (name.empty())
        return NVAPI_PROFILE_NAME_EMPTY;
    for (const auto& p : g_session)
        if (p.name == name)
            return NVAPI_PROFILE_NAME_IN_USE;
    g_session.push_back({name, false, {}, {}, {}});
    *h = handleFor(g_session.size() - 1);
    return NVAPI_OK;
}

NvAPI_Status __cdecl DeleteProfile(NvDRSSessionHandle, NvDRSProfileHandle h) {
    Profile* p = profileOf(h);
    if (!p)
        return NVAPI_INVALID_HANDLE;
    if (p->predefined)
        return NVAPI_ERROR;
    g_session.erase(g_session.begin() + (p - g_session.data()));
    return NVAPI_OK;
}

NvAPI_Status __cdecl CreateApplication(NvDRSSessionHandle, NvDRSProfileHandle h, NVDRS_APPLICATION* app) {
    Profile* p = profileOf(h);
    if (!p)
        return NVAPI_INVALID_HANDLE;
    if (app->version != NVDRS_APPLICATION_VER)
        return NVAPI_INCOMPATIBLE_STRUCT_VERSION;
    const std::wstring name = fromNv(app->appName);
    for (const auto& other : g_session)
        for (const auto& a : other.apps)
            if (lower(a) == lower(name))
                return NVAPI_EXECUTABLE_ALREADY_IN_USE;
    p->apps.push_back(name);
    return NVAPI_OK;
}

NvAPI_Status __cdecl GetSetting(NvDRSSessionHandle, NvDRSProfileHandle h, NvU32 id, NVDRS_SETTING* s) {
    Profile* p = profileOf(h);
    if (!p)
        return NVAPI_INVALID_HANDLE;
    if (s->version != NVDRS_SETTING_VER)
        return NVAPI_INCOMPATIBLE_STRUCT_VERSION;
    const auto user = p->userValues.find(id);
    const auto pre = p->predefinedValues.find(id);
    if (user == p->userValues.end() && pre == p->predefinedValues.end())
        return NVAPI_SETTING_NOT_FOUND;
    s->settingId = id;
    s->settingType = NVDRS_DWORD_TYPE;
    s->settingLocation = NVDRS_CURRENT_PROFILE_LOCATION;
    s->isPredefinedValid = pre != p->predefinedValues.end() ? 1 : 0;
    if (s->isPredefinedValid)
        s->u32PredefinedValue = pre->second;
    s->isCurrentPredefined = user == p->userValues.end() ? 1 : 0;
    s->u32CurrentValue = user != p->userValues.end() ? user->second : pre->second;
    return NVAPI_OK;
}

NvAPI_Status __cdecl SetSetting(NvDRSSessionHandle, NvDRSProfileHandle h, NVDRS_SETTING* s) {
    Profile* p = profileOf(h);
    if (!p)
        return NVAPI_INVALID_HANDLE;
    if (s->version != NVDRS_SETTING_VER || s->settingType != NVDRS_DWORD_TYPE)
        return NVAPI_INVALID_ARGUMENT;
    p->userValues[s->settingId] = s->u32CurrentValue;
    return NVAPI_OK;
}

NvAPI_Status __cdecl DeleteProfileSetting(NvDRSSessionHandle, NvDRSProfileHandle h, NvU32 id) {
    Profile* p = profileOf(h);
    if (!p)
        return NVAPI_INVALID_HANDLE;
    if (!p->userValues.erase(id) && !p->predefinedValues.count(id))
        return NVAPI_SETTING_NOT_FOUND;
    return NVAPI_OK;
}

NvAPI_Status __cdecl RestoreProfileDefaultSetting(NvDRSSessionHandle, NvDRSProfileHandle h, NvU32 id) {
    Profile* p = profileOf(h);
    if (!p)
        return NVAPI_INVALID_HANDLE;
    if (!p->predefinedValues.count(id))
        return NVAPI_SETTING_NOT_FOUND;
    p->userValues.erase(id);
    return NVAPI_OK;
}

void* lookup(const char* name) {
#define VZ_MOCK(api, impl) \
    if (std::strcmp(name, #api) == 0) \
        return reinterpret_cast<void*>(static_cast<decltype(&api)>(&impl));
    VZ_MOCK(NvAPI_Initialize, Initialize)
    VZ_MOCK(NvAPI_Unload, Unload)
    VZ_MOCK(NvAPI_GetErrorMessage, GetErrorMessage)
    VZ_MOCK(NvAPI_SYS_GetDriverAndBranchVersion, GetDriverAndBranchVersion)
    VZ_MOCK(NvAPI_EnumPhysicalGPUs, EnumPhysicalGPUs)
    VZ_MOCK(NvAPI_GPU_GetFullName, GetFullName)
    VZ_MOCK(NvAPI_DRS_CreateSession, CreateSession)
    VZ_MOCK(NvAPI_DRS_DestroySession, DestroySession)
    VZ_MOCK(NvAPI_DRS_LoadSettings, LoadSettings)
    VZ_MOCK(NvAPI_DRS_SaveSettings, SaveSettings)
    VZ_MOCK(NvAPI_DRS_LoadSettingsFromFile, LoadSettingsFromFile)
    VZ_MOCK(NvAPI_DRS_SaveSettingsToFile, SaveSettingsToFile)
    VZ_MOCK(NvAPI_DRS_FindApplicationByName, FindApplicationByName)
    VZ_MOCK(NvAPI_DRS_FindProfileByName, FindProfileByName)
    VZ_MOCK(NvAPI_DRS_GetProfileInfo, GetProfileInfo)
    VZ_MOCK(NvAPI_DRS_CreateProfile, CreateProfile)
    VZ_MOCK(NvAPI_DRS_DeleteProfile, DeleteProfile)
    VZ_MOCK(NvAPI_DRS_CreateApplication, CreateApplication)
    VZ_MOCK(NvAPI_DRS_GetSetting, GetSetting)
    VZ_MOCK(NvAPI_DRS_GetSettingNameFromId, GetSettingNameFromId)
    VZ_MOCK(NvAPI_DRS_SetSetting, SetSetting)
    VZ_MOCK(NvAPI_DRS_DeleteProfileSetting, DeleteProfileSetting)
    VZ_MOCK(NvAPI_DRS_RestoreProfileDefaultSetting, RestoreProfileDefaultSetting)
#undef VZ_MOCK
    return nullptr;
}

} // namespace

extern "C" __declspec(dllexport) void* __cdecl nvapi_QueryInterface(unsigned int id) {
    for (const auto& entry : nvapi_interface_table)
        if (entry.id == id)
            return lookup(entry.func);
    return nullptr;
}
