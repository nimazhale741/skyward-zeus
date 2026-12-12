// skyward-orient: tells the Skyward recovery which way the phone is held
// and how much light there is around it.
//
// It brings the sensor services of the vendor partition up as the system
// would (the sensor co-processor, the node service that makes its services
// visible, the PDR helper, the FastRPC daemon, the Qualcomm sensor HAL), then
// reads the accelerometer and the light sensor through
// android.hardware.sensors@2.1 (HIDL) without the Android framework, and
// writes which way the phone is held:
//
//   p  upright
//   l  sideways, the phone's top toward the left
//   r  sideways, the phone's top toward the right
//
// into /tmp/skyward-orientation, and the light in lux as a decimal number
// into /tmp/skyward-light. The files are written again every second, so
// that their age tells whether this program is still running. A copy that
// finds the first file fresh ends at once: one is already at work.
//
// Layouts follow AOSP 12 (android-12.0.0_r1): system/libhidl, system/libfmq
// and hardware/interfaces/sensors/{1.0,2.1}. The read and write positions of
// a message queue are counted in bytes.
//
// Start it with LD_LIBRARY_PATH=/vendor/lib64:/apex/com.android.vndk.v31/lib64:/system/lib64.
// With the argument "swap", left and right are exchanged.
#include <dlfcn.h>
#include <dirent.h>
#include <fcntl.h>
#include <stdio.h>
#include <signal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <string>
#include <functional>
#include <grp.h>
#include <unistd.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>

static const char* HOLD_FILE = "/tmp/skyward-orientation";
static const char* LIGHT_FILE = "/tmp/skyward-light";
static const char* LOG_FILE = "/tmp/skyward-orient.log";

static double now_s() { struct timespec ts; clock_gettime(CLOCK_MONOTONIC, &ts); return ts.tv_sec + ts.tv_nsec / 1e9; }

static void logmsg(const char* what, long value = 0, bool with_value = false) {
    FILE* f = fopen(LOG_FILE, "a");
    if (!f) return;
    fprintf(f, "[%8.1f] %s", now_s(), what);
    if (with_value) fprintf(f, ": %ld", value);
    fputc('\n', f);
    fclose(f);
}

// ---- HIDL base types (64-bit layouts) ----
template <typename T> struct hidl_vec {
    const T* mBuffer;
    uint32_t mSize;
    bool mOwnsBuffer;
    uint8_t mPad[3];
};
struct native_handle_t { int version; int numFds; int numInts; int data[0]; };

struct Sp { void* ptr; void** refs; Sp(const Sp&); Sp& operator=(const Sp&); ~Sp() {} Sp(void* p, void** r) : ptr(p), refs(r) {} };
struct Ret0 {  // Return<void>
    int32_t exc; int32_t err; std::string msg; bool checked;
    Ret0(const Ret0&) = delete; Ret0& operator=(const Ret0&) = delete;
    Ret0() : exc(0), err(0), msg(), checked(false) {}
    ~Ret0() {}
};
struct RetR {  // Return<Result>
    int32_t exc; int32_t err; std::string msg; bool checked; int32_t val;
    RetR(const RetR&) = delete; RetR& operator=(const RetR&) = delete;
    RetR() : exc(0), err(0), msg(), checked(false), val(-999) {}
    ~RetR() {}
};

// sensors@1.0 types.hal / 2.1 types.hal
struct SensorInfo21 {
    int32_t sensorHandle; int32_t pad0;
    const char* nameBuf; uint32_t nameSize; bool nameOwns; uint8_t namePad[3];
    const char* vendorBuf; uint32_t vendorSize; bool vendorOwns; uint8_t vendorPad[3];
    int32_t version; int32_t type;
    const char* typeBuf; uint32_t typeSize; bool typeOwns; uint8_t typePad[3];
    float maxRange, resolution, power; int32_t minDelay;
    uint32_t fifoReserved, fifoMax;
    const char* permBuf; uint32_t permSize; bool permOwns; uint8_t permPad[3];
    int32_t maxDelay; uint32_t flags;
};
struct Event21 {
    int64_t timestamp; int32_t sensorHandle; int32_t sensorType;
    union { struct { float x, y, z; int8_t status; uint8_t r[3]; } vec3; float data[16]; uint8_t raw[64]; } u;
};
static_assert(sizeof(SensorInfo21) == 112, "SensorInfo size");
static_assert(sizeof(Event21) == 80, "Event size");

typedef Ret0 (*FnSensorsList)(void* self, std::function<void(const hidl_vec<SensorInfo21>&)> cb);
typedef RetR (*FnInitialize)(void* self, const void* evQ, const void* wlQ, const Sp* cb);
typedef RetR (*FnActivate)(void* self, int32_t handle, bool enabled);
typedef RetR (*FnBatch)(void* self, int32_t handle, int64_t periodNs, int64_t maxLatencyNs);

// ---- FMQ (kSynchronizedReadWrite) ----
struct Grantor { uint32_t flags, fdIndex, offset; uint32_t pad; uint64_t extent; };  // 24 bytes
struct MQDesc {  // MQDescriptor<T, kSynchronizedReadWrite>
    Grantor* grantors; uint32_t count; bool owns; uint8_t pad[3];
    native_handle_t* handle; uint32_t quantum; uint32_t flags;
};
static_assert(sizeof(MQDesc) == 32, "MQDescriptor size");

static int (*g_ashmem_create_region)(const char*, size_t);
static int (*g_ashmem_set_prot_region)(int, int);

struct Queue {
    uint8_t* base; size_t mapLen; uint64_t n; uint32_t quantum;
    native_handle_t* nh; MQDesc desc; Grantor g[4];
};

static bool makeQueue(Queue& q, uint64_t n, uint32_t quantum) {
    memset(&q, 0, sizeof(q));
    q.n = n; q.quantum = quantum;
    size_t data = n * quantum;
    size_t total = (data + 16 + 4 + 4095) & ~(size_t)4095;
    int fd = g_ashmem_create_region("MessageQueue", total);
    if (fd < 0) { logmsg("ashmem_create_region failed"); return false; }
    g_ashmem_set_prot_region(fd, 2 /*PROT_WRITE*/ | 1 /*PROT_READ*/);
    q.base = (uint8_t*)mmap(NULL, total, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (q.base == MAP_FAILED) { logmsg("mmap of a message queue failed"); return false; }
    q.mapLen = total;
    memset(q.base, 0, total);
    // The handle is built here rather than by the system helper: version, fd
    // count, int count, then the fd itself.
    q.nh = (native_handle_t*)calloc(1, sizeof(native_handle_t) + sizeof(int));
    q.nh->version = (int)sizeof(native_handle_t); q.nh->numFds = 1; q.nh->numInts = 0;
    q.nh->data[0] = fd;
    // read position, write position, the data, and the notification word
    // after it.
    const uint64_t offsets[4] = {0, 8, 16, 16 + data};
    const uint64_t extents[4] = {8, 8, data, 4};
    for (uint32_t i = 0; i < 4; i++) q.g[i] = {0, 0, (uint32_t)offsets[i], 0, extents[i]};
    q.desc.grantors = q.g; q.desc.count = 4; q.desc.owns = false;
    q.desc.handle = q.nh; q.desc.quantum = quantum; q.desc.flags = 1 /*kSynchronizedReadWrite*/;
    return true;
}

// ---- bringing the sensor services up ----

/// The program whose command line holds `name`, other than this one; none
/// when there is not one.
static pid_t find(const char* name) {
    DIR* dir = opendir("/proc");
    if (!dir) return 0;
    pid_t found = 0;
    for (;;) {
        struct dirent* entry = readdir(dir);
        if (!entry) break;
        if (entry->d_name[0] < '0' || entry->d_name[0] > '9') continue;
        char path[64];
        snprintf(path, sizeof(path), "/proc/%s/cmdline", entry->d_name);
        char line[512] = {0};
        FILE* f = fopen(path, "r");
        if (!f) continue;
        size_t got = fread(line, 1, sizeof(line) - 1, f);
        fclose(f);
        line[got] = 0;
        pid_t pid = (pid_t)atoi(entry->d_name);
        if (pid != getpid() && strstr(line, name) != nullptr) {
            found = pid;
            break;
        }
    }
    closedir(dir);
    return found;
}

/// Whether a program whose command line holds `name` runs.
static bool running(const char* name) { return find(name) != 0; }

/// End the program whose command line holds `name`, if there is one.
static void stop(const char* name) {
    for (int i = 0; i < 8; i++) {
        pid_t pid = find(name);
        if (pid <= 0) return;
        kill(pid, SIGKILL);
        usleep(200000);
    }
}

/// Start a program on its own, apart from this one, with no output. One
/// that `keeps` something on the phone runs as the system runs it, under
/// the system's own name, so that what it keeps stays the system's to read
/// when it runs next; the others run as this one does.
static void start(const char* exe, const char* arg, bool keeps) {
    pid_t pid = fork();
    if (pid != 0) {
        logmsg("started a program", (long)pid, true);
        return;
    }
    setsid();
    if (keeps) {
        // What is written is for the system's eyes only, as it writes it.
        umask(0077);
        if (setgroups(0, nullptr) != 0 || setgid(1000) != 0 || setuid(1000) != 0) {
            _exit(126);
        }
    }
    int null = open("/dev/null", O_RDWR);
    if (null >= 0) {
        dup2(null, 0); dup2(null, 1); dup2(null, 2);
        if (null > 2) close(null);
    }
    execl(exe, exe, arg, (char*)nullptr);
    _exit(127);
}

static bool file_holds(const char* path, const char* word) {
    char text[256] = {0};
    FILE* f = fopen(path, "r");
    if (!f) return false;
    size_t got = fread(text, 1, sizeof(text) - 1, f);
    fclose(f);
    text[got] = 0;
    return strstr(text, word) != nullptr;
}

static void write_sys(const char* path, const char* value) {
    FILE* f = fopen(path, "w");
    if (!f) { logmsg("cannot write", 0); return; }
    fputs(value, f);
    fclose(f);
}

static int boot_wait = 3;

/// Wait for the sensor co-processor to run, for at most `tenths` of a
/// second; gives whether it runs.
static bool wait_running(int tenths) {
    for (int i = 0; i < tenths; i++) {
        if (file_holds("/sys/class/remoteproc/remoteproc2/state", "running")) return true;
        usleep(100000);
    }
    return file_holds("/sys/class/remoteproc/remoteproc2/state", "running");
}

/// Start a service unless it runs, and give it a moment before the next
/// one; one that ends at once, because the service before it is not ready,
/// is started again. Each step waits only as long as it needs.
static void bring(const char* exe, const char* arg, int tenths, bool keeps) {
    for (int tries = 0; tries < 8; tries++) {
        if (running(exe)) break;
        start(exe, arg, keeps);
        usleep(tenths * 100000);
        // Still there after its moment: it is up for good.
        if (running(exe)) return;
        usleep(1000000);
    }
}

/// Bring the sensor services up in the order the system starts them. Those
/// already running are left as they are.
static void bring_up() {
    if (!file_holds("/sys/class/remoteproc/remoteproc2/state", "running")) {
        write_sys("/sys/kernel/boot_slpi/boot", "1");
        wait_running(80);
        // The kernel says "running" as soon as it loads the firmware; the
        // firmware needs moments more before the services can reach it.
        sleep(boot_wait);
        logmsg("the sensor co-processor was started");
    }
    // The node service comes first: without it the HAL finds no sensor that
    // depends on the co-processor; the PDR helper comes before the FastRPC
    // daemon, which needs it. The system starts the node service under a
    // name of its own that carries a network right; it keeps nothing on the
    // phone, so it is left as it ran here before, and the four after it,
    // which keep the sensors' settings, run as the system runs them.
    bring("/vendor/bin/qrtr-ns", "-f", 3, false);
    bring("/vendor/bin/pd-mapper", nullptr, 5, true);
    bring("/vendor/bin/sscrpcd", "sensorspd", 10, true);
    bring("/vendor/bin/sensors.qti", nullptr, 10, true);
    if (!running("android.hardware.sensors@2.1-service.multihal")) {
        start("/vendor/bin/hw/android.hardware.sensors@2.1-service.multihal", nullptr, true);
    }
}

/// The lists the HAL writes beside the system's own while it has found other
/// sensors than the system did; left there, the system would take the next
/// one for its own at its next start.
static void drop_lists() {
    unlink("/mnt/vendor/persist/sensors/sensors_list_new.txt");
    unlink("/mnt/vendor/persist/sensors/sensors_list_bad.txt");
}

static bool write_hold(char hold) {
    char temporary[64];
    snprintf(temporary, sizeof(temporary), "%s.new", HOLD_FILE);
    FILE* f = fopen(temporary, "w");
    if (!f) return false;
    fputc(hold, f);
    fputc('\n', f);
    fclose(f);
    return rename(temporary, HOLD_FILE) == 0;
}

/// Say how much light there is, in lux. Nothing is written before the
/// light sensor has said, so that a file is a reading and not a guess.
static bool write_light(float lux) {
    char temporary[64];
    snprintf(temporary, sizeof(temporary), "%s.new", LIGHT_FILE);
    FILE* f = fopen(temporary, "w");
    if (!f) return false;
    fprintf(f, "%.1f\n", lux);
    fclose(f);
    return rename(temporary, LIGHT_FILE) == 0;
}

int main(int argc, char** argv) {
    const bool swap = argc > 1 && strcmp(argv[1], "swap") == 0;

    // A copy that finds the file written moments ago leaves the work to
    // the program that wrote it.
    struct stat st;
    if (stat(HOLD_FILE, &st) == 0) {
        double age = difftime(time(nullptr), st.st_mtime);
        if (age >= 0 && age < 4) return 0;
    }
    unlink(HOLD_FILE);
    unlink(LIGHT_FILE);
    // Said at once, so that a copy starting beside this one ends; the pages
    // read it as no way said yet.
    write_hold('?');
    logmsg("started");

    void* libcutils = dlopen("libcutils.so", RTLD_NOW);
    void* h21 = dlopen("android.hardware.sensors@2.1.so", RTLD_NOW);
    if (!h21 || !libcutils) {
        logmsg("the sensor interface library did not load; is LD_LIBRARY_PATH set?");
        return 1;
    }
    g_ashmem_create_region = (int (*)(const char*, size_t))dlsym(libcutils, "ashmem_create_region");
    g_ashmem_set_prot_region = (int (*)(int, int))dlsym(libcutils, "ashmem_set_prot_region");
    void* sGet = dlsym(h21, "_ZN7android8hardware7sensors4V2_18ISensors10getServiceERKNSt3__112basic_stringIcNS4_11char_traitsIcEENS4_9allocatorIcEEEEb");
    void* sList = dlsym(h21, "_ZN7android8hardware7sensors4V2_111BpHwSensors18getSensorsList_2_1ENSt3__18functionIFvRKNS0_8hidl_vecINS2_10SensorInfoEEEEEE");
    void* sInit = dlsym(h21, "_ZN7android8hardware7sensors4V2_111BpHwSensors14initialize_2_1ERKNS0_12MQDescriptorINS2_5EventELNS0_8MQFlavorE1EEERKNS4_IjLS6_1EEERKNS_2spINS2_16ISensorsCallbackEEE");
    void* sAct = dlsym(h21, "_ZN7android8hardware7sensors4V2_111BpHwSensors8activateEib");
    void* sBat = dlsym(h21, "_ZN7android8hardware7sensors4V2_111BpHwSensors5batchEill");
    if (!sGet || !sList || !sInit || !sAct || !sBat || !g_ashmem_create_region || !g_ashmem_set_prot_region) {
        logmsg("an entry point of the sensor interface was not found");
        return 1;
    }

    bring_up();

    // Until the HAL answers: some seconds once its programs run. One that
    // has not answered for a while, as may happen when the co-processor's
    // firmware was not ready for them, has its programs started again.
    void* self = nullptr;
    for (int waited = 0; !self; waited++) {
        Sp found = ((Sp (*)(const std::string&, bool))sGet)(std::string("default"), false);
        self = found.ptr;
        if (self) break;
        if (waited % 75 == 0 && waited) {
            logmsg("the sensor service did not answer; its programs are started again");
            stop("android.hardware.sensors@2.1-service.multihal");
            stop("/vendor/bin/sensors.qti");
            stop("/vendor/bin/sscrpcd");
            sleep(1);
            bring_up();
        }
        usleep(200000);
    }

    int32_t accel = -1;
    // The light sensor that is on only while asked: the other of this phone's
    // two wakes the processor for each change of light.
    int32_t illum = -1, any_light = -1;
    auto listed = [&](const hidl_vec<SensorInfo21>& v) {
        for (uint32_t i = 0; i < v.mSize; i++) {
            const SensorInfo21& s = v.mBuffer[i];
            if (s.type == 1 && accel < 0 && s.nameBuf && s.nameSize > 0 && strstr(s.nameBuf, "Accelerometer")) accel = s.sensorHandle;
            if (s.type == 5) {
                if (any_light < 0) any_light = s.sensorHandle;
                if (illum < 0 && s.nameBuf && s.nameSize > 0 && strstr(s.nameBuf, "Light") && !strstr(s.nameBuf, "Wakeup")) illum = s.sensorHandle;
            }
        }
        logmsg("sensors found", (long)v.mSize, true);
    };
    ((FnSensorsList)sList)(self, std::function<void(const hidl_vec<SensorInfo21>&)>(listed));
    logmsg("accelerometer handle", (long)accel, true);
    if (accel < 0) return 1;
    if (illum < 0) illum = any_light;
    logmsg("light sensor handle", (long)illum, true);

    Queue ev, wl;
    if (!makeQueue(ev, 2048, sizeof(Event21))) return 1;
    if (!makeQueue(wl, 16, 4)) return 1;
    // The HAL of this phone takes an empty callback.
    Sp nocallback = {nullptr, nullptr};
    RetR ri = ((FnInitialize)sInit)(self, &ev.desc, &wl.desc, &nocallback);
    logmsg("initialize result", ri.val, true);
    if (ri.exc != 0 || ri.val != 0) return 1;
    RetR rb = ((FnBatch)sBat)(self, accel, 100000000LL, 0LL);
    RetR ra = ((FnActivate)sAct)(self, accel, true);
    logmsg("batch result", rb.val, true);
    logmsg("activate result", ra.val, true);
    if (ra.exc != 0 || ra.val != 0) return 1;

    // The light is read four times a second where it changes; a sensor that
    // cannot be had leaves the pages the slider's brightness.
    bool lit = false;
    if (illum >= 0 && illum != accel) {
        RetR lb = ((FnBatch)sBat)(self, illum, 250000000LL, 0LL);
        RetR la = ((FnActivate)sAct)(self, illum, true);
        lit = lb.exc == 0 && lb.val == 0 && la.exc == 0 && la.val == 0;
        logmsg("light sensor activate result", la.val, true);
    }

    // The accelerometer's frame is the phone's: x toward its right side, y
    // toward its top, z out of the screen. Held flat, gravity is on z; held
    // upright, on y; held sideways, on x, positive with the phone's top
    // toward the left.
    const uint64_t data_bytes = ev.n * sizeof(Event21);
    volatile uint64_t* rp = (volatile uint64_t*)(ev.base + 0);
    volatile uint64_t* wp = (volatile uint64_t*)(ev.base + 8);
    uint64_t r = *rp;
    double gx = 0, gy = 0, gz = 0;
    bool any = false;
    char hold = 0, pending = 0, written = 0;
    double pending_since = 0, last_write = 0, last_drop = 0, last_eval = 0;
    // The last reading of the light and when it came; written at once and
    // again each second.
    float lux = 0;
    bool lit_read = false;
    double lit_at = 0, light_written = 0;

    for (;;) {
        uint64_t w = *wp;
        if (w < r || w - r > data_bytes) r = w > data_bytes ? w - data_bytes : 0;
        for (; r + sizeof(Event21) <= w; r += sizeof(Event21)) {
            const Event21* e = (const Event21*)(ev.base + 16 + (r % data_bytes));
            if (e->sensorHandle == accel && e->sensorType == 1) {
                // A light smoothing, so that a hand's tremble does not count.
                gx += 0.25 * (e->u.vec3.x - gx);
                gy += 0.25 * (e->u.vec3.y - gy);
                gz += 0.25 * (e->u.vec3.z - gz);
                any = true;
            } else if (lit && e->sensorHandle == illum && e->sensorType == 5) {
                float reading = e->u.data[0];
                if (reading >= 0 && reading < 1e6) {
                    lux = reading;
                    lit_read = true;
                    lit_at = now_s();
                }
            }
        }
        *rp = r;

        double t = now_s();
        if (any && t - last_eval >= 0.1) {
            last_eval = t;
            char want = hold;
            double ax = fabs(gx), ay = fabs(gy), az = fabs(gz);
            double magnitude = sqrt(gx * gx + gy * gy + gz * gz);
            // Lying flat, or swung, the phone keeps the way it was held;
            // with none yet, the weaker signal of x and y decides.
            if (magnitude > 5 && magnitude < 15 && (az < 0.8 * magnitude || hold == 0)) {
                if (hold == 'l' || hold == 'r') {
                    // Back upright only well past the halfway angle; to the
                    // other side likewise, without a way station upright.
                    if (ay > 1.3 * ax) {
                        want = 'p';
                    } else if (ax > 1.3 * ay) {
                        want = (gx > 0) != swap ? 'l' : 'r';
                    }
                } else if (ax > 1.3 * ay) {
                    want = (gx > 0) != swap ? 'l' : 'r';
                } else {
                    want = 'p';
                }
            }
            // A new way counts once it has lasted three tenths of a second,
            // so that a hand's passing swing does not.
            if (want != hold) {
                if (want != pending) {
                    pending = want;
                    pending_since = t;
                } else if (t - pending_since >= 0.3) {
                    hold = want;
                    pending = 0;
                    char line[96];
                    snprintf(line, sizeof(line), "the phone is held %c (x %.2f y %.2f z %.2f)", hold, gx, gy, gz);
                    logmsg(line);
                }
            } else {
                pending = 0;
            }
        }
        // Written again every second: a file older than that is of a program
        // that no longer runs.
        if (hold && (hold != written || t - last_write >= 1.0)) {
            if (write_hold(hold)) {
                written = hold;
                last_write = t;
            }
        }
        if (lit_read && (lit_at > light_written || t - light_written >= 1.0)) {
            if (write_light(lux)) light_written = t;
        }
        if (t - last_drop >= 5) {
            last_drop = t;
            drop_lists();
        }
        usleep(20000);
    }
}
