/* run_points.cu: the driver of the GPU tests of the CUDA target (crates/c/tests/cuda_nvcc.rs).
   It loads the PTX of a source (from nvcc or NVRTC) through the driver API, runs its kernel
   over the points of a file for a number of intervals and writes the points back:

     run_points <ptx> <kernel> <points> <out> <t0> <interval> <intervals> <rtol> <atol> <max_steps>

   The interval k runs from t0 + k interval to t0 + (k + 1) interval, every point starting with
   its step of the interval before. It prints the seconds the JIT compilation of the PTX took
   (`load <seconds>`) and, per interval, the wall time of the launch and its synchronization
   and the number of points whose status is not 0 after it (`interval <k> <seconds> <failed>`).

   Built per floating type with nvcc -DREAL=float or -DREAL=double (the default) and linked
   against the driver API (-lcuda). A points file is the state of the kernel's arguments, every
   array a structure of arrays over the points as the kernel takes it, in the byte order of
   the machine: long long n, int n_states, int n_parameters, then y (n_states n REAL),
   p (n_parameters n REAL), h (n REAL), status (n int) and steps (2 n int). */

#include <cuda.h>

#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <initializer_list>
#include <vector>

#ifndef REAL
#define REAL double
#endif

/* A failure exits with 1; the exit of the process releases the context, its module and its
   device memory. */
static void check(CUresult result, const char *what) {
    if (result != CUDA_SUCCESS) {
        const char *name = nullptr;
        cuGetErrorName(result, &name);
        std::fprintf(stderr, "%s: %s\n", what, name ? name : "an unknown error");
        std::exit(1);
    }
}

static void fail(const char *what, const char *path) {
    std::fprintf(stderr, "%s: %s\n", what, path);
    std::exit(1);
}

static std::vector<char> read_file(const char *path) {
    std::FILE *file = std::fopen(path, "rb");
    if (!file) fail("cannot open", path);
    std::vector<char> bytes;
    char buffer[1 << 16];
    size_t read;
    while ((read = std::fread(buffer, 1, sizeof buffer, file)) > 0) bytes.insert(bytes.end(), buffer, buffer + read);
    std::fclose(file);
    return bytes;
}

/* The points of a file: the header and the arrays of the kernel. */
struct Points {
    long long n = 0;
    int n_states = 0;
    int n_parameters = 0;
    std::vector<REAL> y, p, h;
    std::vector<int> status, steps;
};

template <typename T>
static void take(const std::vector<char> &bytes, size_t &at, T *out, size_t count, const char *path) {
    const size_t size = count * sizeof(T);
    if (at + size > bytes.size()) fail("a points file too short", path);
    std::memcpy(out, bytes.data() + at, size);
    at += size;
}

static Points read_points(const char *path) {
    const std::vector<char> bytes = read_file(path);
    Points points;
    size_t at = 0;
    take(bytes, at, &points.n, 1, path);
    take(bytes, at, &points.n_states, 1, path);
    take(bytes, at, &points.n_parameters, 1, path);
    const size_t n = (size_t)points.n;
    points.y.resize((size_t)points.n_states * n);
    points.p.resize((size_t)points.n_parameters * n);
    points.h.resize(n);
    points.status.resize(n);
    points.steps.resize(2 * n);
    take(bytes, at, points.y.data(), points.y.size(), path);
    take(bytes, at, points.p.data(), points.p.size(), path);
    take(bytes, at, points.h.data(), n, path);
    take(bytes, at, points.status.data(), n, path);
    take(bytes, at, points.steps.data(), 2 * n, path);
    if (at != bytes.size()) fail("a points file too long", path);
    return points;
}

template <typename T>
static void put(std::FILE *file, const T *values, size_t count, const char *path) {
    if (std::fwrite(values, sizeof(T), count, file) != count) fail("cannot write", path);
}

static void write_points(const char *path, const Points &points) {
    std::FILE *file = std::fopen(path, "wb");
    if (!file) fail("cannot create", path);
    put(file, &points.n, 1, path);
    put(file, &points.n_states, 1, path);
    put(file, &points.n_parameters, 1, path);
    put(file, points.y.data(), points.y.size(), path);
    put(file, points.p.data(), points.p.size(), path);
    put(file, points.h.data(), points.h.size(), path);
    put(file, points.status.data(), points.status.size(), path);
    put(file, points.steps.data(), points.steps.size(), path);
    if (std::fclose(file) != 0) fail("cannot write", path);
}

/* A device copy of the array values. */
template <typename T>
static CUdeviceptr upload(const std::vector<T> &values) {
    CUdeviceptr device = 0;
    const size_t size = values.size() * sizeof(T);
    /* a parameterless model has an empty p: allocate one byte so the pointer is valid */
    check(cuMemAlloc(&device, size > 0 ? size : 1), "cuMemAlloc");
    if (size > 0) check(cuMemcpyHtoD(device, values.data(), size), "cuMemcpyHtoD");
    return device;
}

template <typename T>
static void download(std::vector<T> &values, CUdeviceptr device) {
    if (!values.empty()) check(cuMemcpyDtoH(values.data(), device, values.size() * sizeof(T)), "cuMemcpyDtoH");
}

static double seconds_since(std::chrono::steady_clock::time_point start) {
    return std::chrono::duration<double>(std::chrono::steady_clock::now() - start).count();
}

int main(int argc, char **argv) {
    if (argc != 11) {
        std::fprintf(stderr,
                     "usage: %s <ptx> <kernel> <points> <out> <t0> <interval> <intervals> <rtol> <atol> <max_steps>\n",
                     argv[0]);
        return 2;
    }
    const char *ptx_path = argv[1], *kernel = argv[2], *in = argv[3], *out = argv[4];
    const double t0 = std::atof(argv[5]), interval = std::atof(argv[6]);
    const int intervals = std::atoi(argv[7]);
    const REAL rtol = (REAL)std::atof(argv[8]), atol = (REAL)std::atof(argv[9]);
    int max_steps = std::atoi(argv[10]);

    std::vector<char> ptx = read_file(ptx_path);
    ptx.push_back('\0');
    Points points = read_points(in);

    check(cuInit(0), "cuInit");
    CUdevice device;
    check(cuDeviceGet(&device, 0), "cuDeviceGet");
    CUcontext context;
    check(cuDevicePrimaryCtxRetain(&context, device), "cuDevicePrimaryCtxRetain");
    check(cuCtxSetCurrent(context), "cuCtxSetCurrent");

    /* the JIT compilation of the PTX, with its log on a failure */
    static char log[1 << 16];
    CUjit_option options[] = {CU_JIT_ERROR_LOG_BUFFER, CU_JIT_ERROR_LOG_BUFFER_SIZE_BYTES};
    void *values[] = {log, (void *)(size_t)sizeof log};
    CUmodule module;
    const auto load = std::chrono::steady_clock::now();
    const CUresult loaded = cuModuleLoadDataEx(&module, ptx.data(), 2, options, values);
    if (loaded != CUDA_SUCCESS) std::fprintf(stderr, "%s\n", log);
    check(loaded, "cuModuleLoadDataEx");
    std::printf("load %.9e\n", seconds_since(load));
    CUfunction function;
    check(cuModuleGetFunction(&function, module, kernel), kernel);

    CUdeviceptr y = upload(points.y), p = upload(points.p), h = upload(points.h);
    CUdeviceptr status = upload(points.status), steps = upload(points.steps);
    long long n = points.n;
    const unsigned block = 128;
    const unsigned long long blocks = ((unsigned long long)n + block - 1) / block;
    if (blocks > 0x7fffffffULL) fail("too many points", in);
    for (int k = 0; k < intervals; k++) {
        REAL a = (REAL)(t0 + k * interval), b = (REAL)(t0 + (k + 1) * interval);
        REAL r = rtol, s = atol;
        void *arguments[] = {&n, &a, &b, &y, &p, &h, &status, &steps, &r, &s, &max_steps};
        const auto start = std::chrono::steady_clock::now();
        if (n > 0) check(cuLaunchKernel(function, (unsigned)blocks, 1, 1, block, 1, 1, 0, nullptr, arguments, nullptr), "cuLaunchKernel");
        check(cuCtxSynchronize(), "the kernel");
        const double elapsed = seconds_since(start);
        download(points.status, status);
        long long failed = 0;
        for (int value : points.status) failed += value != 0;
        std::printf("interval %d %.9e %lld\n", k, elapsed, failed);
    }
    download(points.y, y);
    download(points.h, h);
    download(points.steps, steps);
    for (CUdeviceptr buffer : {y, p, h, status, steps}) check(cuMemFree(buffer), "cuMemFree");
    check(cuModuleUnload(module), "cuModuleUnload");
    check(cuDevicePrimaryCtxRelease(device), "cuDevicePrimaryCtxRelease");
    write_points(out, points);
    return 0;
}
