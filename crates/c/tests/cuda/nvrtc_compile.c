/* nvrtc_compile.c: compiles a CUDA source with NVRTC into PTX, for the tests of the CUDA target
   (crates/c/tests/cuda_nvcc.rs), as a program would compile the source at run time:

     nvrtc_compile <source> <ptx> [option...]

   The options go to nvrtcCompileProgram as they are (-DREAL=float, -std=c++17,
   --gpu-architecture=compute_89). It prints the log of the compilation on stderr and exits
   with 1 where the compilation fails. Built with the host C compiler against nvrtc.h and
   libnvrtc. */

#include <nvrtc.h>
#include <stdio.h>
#include <stdlib.h>

static void check(nvrtcResult result, const char *what) {
    if (result != NVRTC_SUCCESS) {
        fprintf(stderr, "%s: %s\n", what, nvrtcGetErrorString(result));
        exit(1);
    }
}

static char *read_file(const char *path) {
    FILE *file = fopen(path, "rb");
    if (!file) {
        fprintf(stderr, "cannot open %s\n", path);
        exit(1);
    }
    size_t size = 0, capacity = 1 << 16, read;
    char *text = malloc(capacity);
    while (text && (read = fread(text + size, 1, capacity - size - 1, file)) > 0) {
        size += read;
        if (capacity - size == 1) text = realloc(text, capacity *= 2);
    }
    fclose(file);
    if (!text) {
        fprintf(stderr, "out of memory reading %s\n", path);
        exit(1);
    }
    text[size] = '\0';
    return text;
}

int main(int argc, char **argv) {
    if (argc < 3) {
        fprintf(stderr, "usage: %s <source> <ptx> [option...]\n", argv[0]);
        return 2;
    }
    char *source = read_file(argv[1]);
    nvrtcProgram program;
    check(nvrtcCreateProgram(&program, source, argv[1], 0, NULL, NULL), "nvrtcCreateProgram");
    const nvrtcResult compiled = nvrtcCompileProgram(program, argc - 3, (const char *const *)(argv + 3));
    size_t log_size = 0;
    check(nvrtcGetProgramLogSize(program, &log_size), "nvrtcGetProgramLogSize");
    if (log_size > 1) {
        char *log = malloc(log_size);
        if (log && nvrtcGetProgramLog(program, log) == NVRTC_SUCCESS) fprintf(stderr, "%s\n", log);
        free(log);
    }
    check(compiled, "nvrtcCompileProgram");
    size_t ptx_size = 0;
    check(nvrtcGetPTXSize(program, &ptx_size), "nvrtcGetPTXSize");
    /* the size counts the terminating 0: a PTX of no character is a failure of NVRTC */
    if (ptx_size <= 1) {
        fprintf(stderr, "NVRTC gave no PTX\n");
        return 1;
    }
    char *ptx = malloc(ptx_size);
    if (!ptx) {
        fprintf(stderr, "out of memory\n");
        return 1;
    }
    check(nvrtcGetPTX(program, ptx), "nvrtcGetPTX");
    FILE *out = fopen(argv[2], "wb");
    /* the PTX without its terminating 0 */
    if (!out || fwrite(ptx, 1, ptx_size - 1, out) != ptx_size - 1 || fclose(out) != 0) {
        fprintf(stderr, "cannot write %s\n", argv[2]);
        return 1;
    }
    check(nvrtcDestroyProgram(&program), "nvrtcDestroyProgram");
    free(ptx);
    free(source);
    return 0;
}
