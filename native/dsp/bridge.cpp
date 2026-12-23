// the plain c door between hummoth's rust and mochy's mixer and 3d room, with stereo floats going in and coming out in place
#include "fx/engine.h"
#include "fx/liveprog.h"
#include "fx/model.h"
#include "stage/engine.h"

#include <cstdio>
#include <string>
#include <vector>

using fx::Model;

namespace {

std::string text(const char* s) { return s ? std::string(s) : std::string(); }

// hands a string over without either side freeing the other's memory: how long it is, and as much as fits
int give(const std::string& s, char* out, int room) {
    const int n = static_cast<int>(s.size());
    if (out != nullptr) std::memcpy(out, s.data(), static_cast<size_t>(std::min(n, room)));
    return n;
}

void appendJson(std::string& out, const std::string& s) {
    out += '"';
    for (char c : s) {
        if (c == '"' || c == '\\') {
            out += '\\';
            out += c;
        } else if (static_cast<unsigned char>(c) < 0x20) {
            out += ' ';
        } else {
            out += c;
        }
    }
    out += '"';
}

void appendNumber(std::string& out, float v) {
    char buffer[32];
    snprintf(buffer, sizeof(buffer), "%.6g", static_cast<double>(v));
    out += buffer;
}

// one effect kind as the kotlin catalog reads it
void appendInfo(std::string& out, const std::string& key, const fx::PluginInfo& info) {
    out += "{\"key\":";
    appendJson(out, key);
    out += ",\"id\":";
    appendJson(out, info.id);
    out += ",\"name\":";
    appendJson(out, info.name);
    out += ",\"category\":";
    appendJson(out, info.category);
    out += ",\"description\":";
    appendJson(out, info.description);
    out += ",\"showsTail\":";
    out += info.showsTail ? "true" : "false";
    out += ",\"stereoOnly\":";
    out += info.stereoOnly ? "true" : "false";
    out += ",\"params\":[";
    for (size_t i = 0; i < info.params.size(); i++) {
        const fx::ParamInfo& p = info.params[i];
        if (i) out += ',';
        out += "{\"id\":";
        appendJson(out, p.id);
        out += ",\"name\":";
        appendJson(out, p.name);
        out += ",\"unit\":";
        appendJson(out, p.unit);
        out += ",\"min\":";
        appendNumber(out, p.min);
        out += ",\"max\":";
        appendNumber(out, p.max);
        out += ",\"def\":";
        appendNumber(out, p.def);
        out += ",\"scale\":";
        out += std::to_string(static_cast<int>(p.scale));
        out += ",\"choices\":";
        appendJson(out, p.choices);
        out += '}';
    }
    out += "],\"meters\":[";
    for (size_t i = 0; i < info.meters.size(); i++) {
        const fx::MeterInfo& m = info.meters[i];
        if (i) out += ',';
        out += "{\"id\":";
        appendJson(out, m.id);
        out += ",\"name\":";
        appendJson(out, m.name);
        out += ",\"unit\":";
        appendJson(out, m.unit);
        out += ",\"min\":";
        appendNumber(out, m.min);
        out += ",\"max\":";
        appendNumber(out, m.max);
        out += '}';
    }
    out += "],\"presets\":[";
    for (size_t i = 0; i < info.presets.size(); i++) {
        if (i) out += ',';
        out += "{\"name\":";
        appendJson(out, info.presets[i].name);
        out += ",\"values\":[";
        for (size_t v = 0; v < info.presets[i].values.size(); v++) {
            if (v) out += ',';
            appendNumber(out, info.presets[i].values[v]);
        }
        out += "]}";
    }
    out += "]}";
}

}  // namespace

extern "C" {

void* hm_mixer_new(int rate) { return new fx::Engine(rate, 2); }
void hm_mixer_free(void* e) { delete static_cast<fx::Engine*>(e); }
bool hm_mixer_process(void* e, float* io, int frames) { return static_cast<fx::Engine*>(e)->process(io, io, frames); }
void hm_mixer_reset(void* e) { static_cast<fx::Engine*>(e)->reset(); }

void hm_mix_begin() { Model::get().begin(); }
void hm_mix_bus(int id, bool songIn, int focus, uint32_t sends, bool master) { Model::get().addBus(id, songIn, focus, sends, master); }
// vars are the script's knob names, one per line
void hm_mix_slot(int bus, uint64_t uid, const char* type, const char* source, const char* vars, uint32_t revision, const float* values, int count) {
    std::vector<std::string> names;
    std::string name;
    for (char c : text(vars)) {
        if (c == '\n') {
            names.push_back(name);
            name.clear();
        } else {
            name += c;
        }
    }
    Model::get().addSlot(bus, uid, text(type), text(source), names, revision, values, count);
}
void hm_mix_commit(bool enabled) { Model::get().commit(enabled); }

void hm_mix_bus_control(int id, float gainDb, float pan, bool mute, bool solo) {
    if (id < 0 || id > fx::Master) return;
    fx::BusControl& c = Model::get().bus[id];
    c.gainDb.store(gainDb, std::memory_order_relaxed);
    c.pan.store(pan, std::memory_order_relaxed);
    c.mute.store(mute, std::memory_order_relaxed);
    c.solo.store(solo, std::memory_order_relaxed);
}
void hm_mix_send(int from, int to, float level) {
    if (from < 0 || from >= fx::MaxBuses || to < 0 || to > fx::Master) return;
    Model::get().send[from][to].store(fx::clampf(level, 0.0f, 1.0f), std::memory_order_relaxed);
}
void hm_mix_params(uint64_t uid, const float* values, int count) {
    if (auto control = Model::get().control(uid)) control->set(values, count);
}
void hm_mix_bypass(uint64_t uid, bool bypassed) {
    if (auto control = Model::get().control(uid)) control->bypass.store(bypassed, std::memory_order_relaxed);
}
void hm_mix_metering(bool on) { Model::get().metering.store(on, std::memory_order_relaxed); }
// left and right peaks per bus with the master last, then whether it clipped
void hm_mix_peaks(float* out) { Model::get().readPeaks(out, (fx::MaxBuses + 1) * 2 + 1); }
int hm_mix_problem(uint64_t uid, char* out, int room) {
    auto control = Model::get().control(uid);
    if (!control) return 0;
    if (control->report) {
        std::lock_guard<std::mutex> guard(control->report->lock);
        if (!control->report->problem.empty()) return give(control->report->problem, out, room);
    }
    return give(control->takeProblem(), out, room);
}
int hm_mix_check_script(const char* source, char* out, int room) { return give(fx::checkScript(text(source)), out, room); }
int hm_mix_builtins(char* out, int room) {
    std::string json = "[";
    for (const fx::PluginType& type : fx::builtinTypes()) {
        if (json.size() > 1) json += ',';
        appendInfo(json, type.info.id, type.info);
    }
    return give(json + ']', out, room);
}

bool hm_room_load(const uint8_t* data, size_t size) { return stage::loadHrtf(data, size); }
void* hm_room_new(int rate) { return new stage::Engine(rate, 2); }
void hm_room_free(void* e) { delete static_cast<stage::Engine*>(e); }
int hm_room_param_count() { return stage::ParamCount; }
void hm_room_params(void* e, const float* values, int count) {
    if (count == stage::ParamCount) static_cast<stage::Engine*>(e)->setParams(values, count);
}
bool hm_room_process(void* e, float* io, int frames) { return static_cast<stage::Engine*>(e)->process(io, io, frames); }
void hm_room_clear(void* e) { static_cast<stage::Engine*>(e)->clear(); }

}
