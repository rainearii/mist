-- Mudlet's speech-to-text contract for a build without a speech engine.
-- No microphone, native libraries or downloads are involved.
local platform, arch = ...
local api = {}
local unavailable = "this build of Mist cannot load a speech engine library"
local announcing = false
local function refuse(message)
  if not announcing then
    announcing = true
    local ok, err = pcall(raiseEvent, "sysSTTError", message)
    announcing = false
    if not ok then error(err, 2) end
  end
  return nil, message
end
local function disabled() return false end
local function idle() return true end
api.available, api.initialized, api.listening = disabled, disabled, disabled
api.stop, api.cancel, api.close = idle, idle, idle
api.unloadLibrary, api.reloadLibrary = idle, disabled
function api.listModels() return {} end
function api.getModelPath() return getMudletHomeDir() .. "/speech/models" end
function api.getLibraryPath() return getMudletHomeDir() .. "/speech/lib" end
function api.getPlatformKey()
  if platform == "macos" then return platform end
  if platform == "linux" and (arch == "x86_64" or arch == "aarch64") then
    return platform .. "-" .. arch
  end
  if platform == "windows" then
    if arch == "x86" then return "windows-x86" end
    if arch == "x86_64" then return "windows-x64" end
  end
end
function api.getInfo()
  return {
    backend="", state="uninitialized", available=false, initialized=false,
    listening=false, modelPath="", searchPaths={}, silenceTimeout=0,
    audioLevel=0, sensitivity="default",
    capabilities={biasing=false, grammar=false, words=false,
                  sensitivityTuning=false, onDevice=false},
  }
end
function api.init(path)
  if path ~= nil and type(path) ~= "string" then error("expected a model path", 2) end
  if path == "" then return refuse("model path is empty") end
  return refuse(unavailable)
end
function api.start() return refuse("no speech model loaded") end
api.toggle = api.start
function api.setSilenceTimeout(ms)
  if type(ms) ~= "number" then error("expected a duration in milliseconds", 2) end
  if ms < 0 then return nil, "silence timeout must be nonnegative" end
  return nil, unavailable
end
function api.setSensitivity(mode)
  if mode ~= "short" and mode ~= "default" and mode ~= "long" then
    return nil, 'sensitivity must be "short", "default" or "long", got "' .. tostring(mode) .. '"'
  end
  return nil, unavailable
end
function api.setVocabulary(words)
  if type(words) ~= "table" then error("expected a vocabulary table", 2) end
  return nil, unavailable
end
stt = api
