// ============================================================================
//  reduce_sum.cu —— CUDA 归约(Reduction)算子 · 保姆式教学版
//
//  任务：把 4,194,304 个 float 求和，一个都不能错。
//
//  三步进化路线（也是几乎所有 CUDA 教材/面试的标准路线）：
//    v1  grid-stride 循环 + atomicAdd     —— 最容易写「对」，学会线程编号
//    v2  共享内存 + 树形归约（单个 block） —— 学 __shared__ 和 __syncthreads
//    v3  多 block 两阶段归约              —— 真实落地的形态
//
//  本机编译（RTX 3070 Ti Laptop = Ampere = sm_86，CUDA 12.9）：
//    nvcc -O3 -arch=sm_86 -Xcompiler "/utf-8" -o reduce_sum.exe reduce_sum.cu
//  运行：
//    .\reduce_sum.exe
// ============================================================================

#include <cstdio>
#include <cstdlib>
#include <cmath>
#include <chrono>

// ---------------------------------------------------------------------------
// CUDA_CHECK：把每一步的错误码翻译成人话。
// 写 CUDA 的铁律：「每一个 API 调用都要检查」。错误越早暴露越好找，
// 否则错误会潜伏到之后某个莫名其妙的 cudaMemcpy 才爆出来。
// ---------------------------------------------------------------------------
#define CUDA_CHECK(call)                                                    \
    do {                                                                   \
        cudaError_t _e = (call);                                           \
        if (_e != cudaSuccess) {                                          \
            std::fprintf(stderr, "CUDA error at %s:%d [%s]: %s\n",        \
                         __FILE__, __LINE__, #call,                         \
                         cudaGetErrorString(_e));                           \
            std::exit(EXIT_FAILURE);                                        \
        }                                                                  \
    } while (0)

// 两个「经验起点」数字（调优时可以改，不是天条）：
#define BLK        256   // 每个 block 的线程数：32 的倍数 + 2 的幂，常见 128~512
#define NUM_BLOCKS 64    // block 数量：64*256 = 16384 个线程，先把内存带宽喂饱
#define ROUNDS     100   // 性能测试跑几遍取平均

// ============================================================================
// 第 1 版 · 原子加方案 —— 先算对，再谈优雅
// ============================================================================
// 必须先记住的「街道地址」（学 CUDA 第一件事）：
//   threadIdx.x —— 我在「本 block 内」的座位号             0..255
//   blockIdx.x  —— 「本 block」在整个网格(grid)里的排号     0..63
//   blockDim.x  —— 每个 block 的总人数                     256
//   gridDim.x   —— 网格里的 block 总数                     64
//
//   我的全球工号  = blockIdx.x * blockDim.x + threadIdx.x
//   全体工友总数  = gridDim.x  * blockDim.x
//
// 思路：
//   1) 数据有 400 万个，但线程只有 1.6 万个 —— 用 grid-stride 循环分活：
//      每人从自己的工号位置起步，每轮跨「总线程数」步去领下一块，直到搬空。
//   2) 每人把自己分到的数加进寄存器变量 local —— 寄存器是线程私有的，
//      怎么加都不会打架（不经全局内存，还特别快）。
//   3) 最后难点只剩一处：16384 个「部分和」都要往同一个 out 里加。
//      普通的 out += x 是「读→加→写」三步，多线程同时做会互相覆盖。
//      atomicAdd = 硬件保证三步一气呵成、绝不插队 —— 正确，但要排队，慢。
//      所以只在「每个线程手里只剩 1 个数」时才做这一步。
__global__ void reduce_v1_atomic(const float* __restrict__ in,
                                 float*       __restrict__ out,   // 使用前必须清零！
                                 int          n)
{
    int   global_tid = blockIdx.x * blockDim.x + threadIdx.x;   // 我的全球工号
    int   stride     = gridDim.x  * blockDim.x;                  // 总线程数
    float local      = 0.0f;                                    // 我的寄存器小账本

    for (int i = global_tid; i < n; i += stride)   // grid-stride 循环：错开起步，齐步走
        local += in[i];

    atomicAdd(out, local);       // 16384 次原子加：正确，但这一步在硬件上排队
}

// ============================================================================
// 第 2 版 · 树形归约（单个 block）—— 归约界的「乘法口诀表」
// ============================================================================
// 8 个数的归约就像「淘汰赛」：
//
//     [1]  [2]  [3]  [4]  [5]  [6]  [7]  [8]    ← 8 个线程，每人领 1 个数，
//        \ /       \ /       \ /       \ /        搬进共享内存
//        [3]      [7]      [11]      [15]      ← 第 1 轮：两两相加，剩 4 个
//           \    /            \    /
//           [10]              [26]             ← 第 2 轮：剩 2 个
//               \            /
//                     [36]                     ← 第 3 轮：冠军就是总和
//
// 轮数只有 log2(个数)：8 个数 3 轮，256 个数 8 轮 —— 树高只有 log 层。
//
// 两件新兵器：
//   __shared__      block 自带的一小块片上缓存（几十 KB），比全局内存快一个
//                   量级，且 block 内所有线程都能读/写它 —— 当「记分牌」用。
//   __syncthreads() block 内的军训口令：人没到齐谁也不许动；过了口令，
//                   之前写进共享内存的值保证对全 block 可见。
//                   ⚠️ 口令必须让 block 内「所有」线程都能走到，
//                   放进只有部分人进得去的 if 里 = 死锁。
__global__ void reduce_v2_oneblock(const float* __restrict__ in,
                                   float*       __restrict__ out,
                                   int          n)            // 只拿 n <= BLK 演示
{
    __shared__ float sdata[BLK];               // 记分牌：整个 block 共享
    int tid = threadIdx.x;                      // 座位号 0..255
    int i   = blockIdx.x * blockDim.x + tid;    // 数据下标（单 block 时就等于 tid）

    sdata[tid] = (i < n) ? in[i] : 0.0f;        // 座位比数据多？空座补 0，参与运算等于没参与
    __syncthreads();                            // 谁都没搬完，谁也不许先加

    for (int half = BLK / 2; half > 0; half >>= 1) {  // 轮次：128, 64, 32, ... 1
        if (tid < half) {                       // 每轮只有前半线程干活，后半「观战」
            sdata[tid] += sdata[tid + half];    // 我和我的「对角线搭档」相加
        }
        __syncthreads();                        // 口令放在 if 外面，全员参与！
    }
    if (tid == 0)                               // 树根只剩 sdata[0]，0 号线程写出
        out[blockIdx.x] = sdata[0];
}

// ============================================================================
// 第 3 版 · 两阶段归约 ——「人人有活干，最后小收尾」
// ============================================================================
// 阶段 A：64 个 block 各自把一大片数据归约成 1 个「部分和」
//         → 写进中转站 partials[64]
//         （= v1 的 grid-stride 领活 + v2 的块内树形折叠，拼装而成）
// 阶段 B：再启动 1 个 block，把 64 个部分和再归一次 → 最终答案
//         （直接复用 v2 的 kernel！真实项目里这一步拷回 CPU 加也行，量太小了）
__global__ void reduce_v3_blocks(const float* __restrict__ in,
                                 float*       __restrict__ partials,
                                 int          n)
{
    __shared__ float sdata[BLK];
    int tid    = threadIdx.x;
    int i      = blockIdx.x * blockDim.x + tid;
    int stride = gridDim.x * blockDim.x;

    float local = 0.0f;                         // 先把一大片数折进自己的寄存器
    for (; i < n; i += stride)
        local += in[i];

    sdata[tid] = local;                          // 寄存器 → 记分牌
    __syncthreads();                             // 256 个局部和全部就位

    for (int half = BLK / 2; half > 0; half >>= 1) {  // 和 v2 完全一样的树木折叠
        if (tid < half)
            sdata[tid] += sdata[tid + half];
        __syncthreads();
    }
    if (tid == 0)
        partials[blockIdx.x] = sdata[0];        // 64 份「部分和」存档
}

// ============================================================================
// main：跑通三个版本 + 结果验证 + 性能对比
// ============================================================================
int main()
{
    // ---------- 0. 认识一下这张卡 ----------
    cudaDeviceProp prop{};
    CUDA_CHECK(cudaGetDeviceProperties(&prop, 0));
    std::fprintf(stderr, ""
        "[GPU] %s | SM x %d | compute capability %d.%d\n",
        prop.name, prop.multiProcessorCount, prop.major, prop.minor);

    // ---------- 1. 主机端准备数据 ----------
    const int N = 1 << 22;                       // 4,194,304 个 float
    float* h = (float*)std::malloc(N * sizeof(float));
    for (int i = 0; i < N; ++i)
        h[i] = 1.0f;   // 全填 1 ⇒ 精确答案就是 N，验证起来最安心。
                       // 想玩随机数？改成 (rand() % 1000) / 1000.0f，
                       // 但浮点加法与顺序有关，校验得放宽为「相对误差 < 1e-4」。

    // CPU 单线程参考答案（顺便当性能对照组）
    auto  c0 = std::chrono::high_resolution_clock::now();
    double gold = 0.0;
    for (int i = 0; i < N; ++i)
        gold += h[i];
    auto  c1 = std::chrono::high_resolution_clock::now();
    double cpu_ms = std::chrono::duration<double, std::milli>(c1 - c0).count();

    // ---------- 2. 显存分配 + 数据上卡 ----------
    // 类比：cudaMalloc ≈ malloc（但分配在显存），cudaMemcpy ≈ memcpy（注意方向参数）
    float *d_in, *d_out, *d_partials;
    CUDA_CHECK(cudaMalloc(&d_in,       N          * sizeof(float)));
    CUDA_CHECK(cudaMalloc(&d_out,      1          * sizeof(float)));
    CUDA_CHECK(cudaMalloc(&d_partials, NUM_BLOCKS * sizeof(float)));   // v3 的中转站
    CUDA_CHECK(cudaMemcpy(d_in, h, N * sizeof(float), cudaMemcpyHostToDevice));

    cudaEvent_t ev0, ev1;                       // GPU 计时器：发令枪 / 终点线
    CUDA_CHECK(cudaEventCreate(&ev0));
    CUDA_CHECK(cudaEventCreate(&ev1));

    // ============ v1：grid-stride + atomicAdd ============
    CUDA_CHECK(cudaMemset(d_out, 0, sizeof(float)));          // 原子加的前提：目的地先清零
    reduce_v1_atomic<<<NUM_BLOCKS, BLK>>>(d_in, d_out, N);
    CUDA_CHECK(cudaGetLastError());              // 异步启动，配置错误要立刻查

    float r1 = 0.0f;
    CUDA_CHECK(cudaMemcpy(&r1, d_out, sizeof(float), cudaMemcpyDeviceToHost));

    reduce_v1_atomic<<<NUM_BLOCKS, BLK>>>(d_in, d_out, N);   // 预热一遍（排除 JIT/冷启动）
    CUDA_CHECK(cudaDeviceSynchronize());
    CUDA_CHECK(cudaEventRecord(ev0));
    for (int r = 0; r < ROUNDS; ++r)                         // 连跑 100 遍，只测速不验值
        reduce_v1_atomic<<<NUM_BLOCKS, BLK>>>(d_in, d_out, N);
    CUDA_CHECK(cudaEventRecord(ev1));
    CUDA_CHECK(cudaEventSynchronize(ev1));
    float ms1 = 0.0f;
    CUDA_CHECK(cudaEventElapsedTime(&ms1, ev0, ev1));
    ms1 /= ROUNDS;

    // ============ v2：单 block 树形（教学演示） ============
    // 故意求 17 个 1（「非整」的数）—— 检验空座补 0 的边界逻辑。
    int demo_n = 17;
    reduce_v2_oneblock<<<1, BLK>>>(d_in, d_out, demo_n);
    CUDA_CHECK(cudaGetLastError());
    float r2 = 0.0f;
    CUDA_CHECK(cudaMemcpy(&r2, d_out, sizeof(float), cudaMemcpyDeviceToHost));

    // ============ v3：两阶段 ============
    reduce_v3_blocks<<<NUM_BLOCKS, BLK>>>(d_in, d_partials, N);       // 阶段 A
    CUDA_CHECK(cudaGetLastError());
    reduce_v2_oneblock<<<1, BLK>>>(d_partials, d_out, NUM_BLOCKS);    // 阶段 B（复用 v2！）
    CUDA_CHECK(cudaGetLastError());
    float r3 = 0.0f;
    CUDA_CHECK(cudaMemcpy(&r3, d_out, sizeof(float), cudaMemcpyDeviceToHost));

    reduce_v3_blocks<<<NUM_BLOCKS, BLK>>>(d_in, d_partials, N);       // 预热
    reduce_v2_oneblock<<<1, BLK>>>(d_partials, d_out, NUM_BLOCKS);
    CUDA_CHECK(cudaDeviceSynchronize());
    CUDA_CHECK(cudaEventRecord(ev0));
    for (int r = 0; r < ROUNDS; ++r) {
        reduce_v3_blocks<<<NUM_BLOCKS, BLK>>>(d_in, d_partials, N);
        reduce_v2_oneblock<<<1, BLK>>>(d_partials, d_out, NUM_BLOCKS);
    }
    CUDA_CHECK(cudaEventRecord(ev1));
    CUDA_CHECK(cudaEventSynchronize(ev1));
    float ms3 = 0.0f;
    CUDA_CHECK(cudaEventElapsedTime(&ms3, ev0, ev1));
    ms3 /= ROUNDS;

    // ---------- 成绩单 ----------
    double gbs_v1 = N * 4.0 / (ms1 * 1e6);       // 带宽：读 16MB 内存用了多久
    double gbs_v3 = N * 4.0 / (ms3 * 1e6);
    bool ok1 = std::fabs((double)r1 - gold) < 0.5;
    bool ok2 = std::fabs((double)r2 - 17.0) < 0.5;
    bool ok3 = std::fabs((double)r3 - gold) < 0.5;

    std::printf("\n================= REPORT =================\n");
    std::printf("N = %d floats (%.1f MB), golden = %.1f\n\n", N, N * 4 / 1048576.0, gold);
    std::printf("CPU single  : %10.1f  (%7.3f ms)      [reference]\n", gold, cpu_ms);
    std::printf("v1 atomic   : %10.1f  %s  %7.3f ms  %8.1f GB/s\n", r1, ok1 ? "OK" : "BAD!!", ms1, gbs_v1);
    std::printf("v2 oneblock : %10.1f  %s  (demo: sum of first 17 elements)\n", r2, ok2 ? "OK" : "BAD!!");
    std::printf("v3 two-stage: %10.1f  %s  %7.3f ms  %8.1f GB/s\n", r3, ok3 ? "OK" : "BAD!!", ms3, gbs_v3);
    std::printf("==========================================\n");

    // ---------- 收摊 ----------
    CUDA_CHECK(cudaEventDestroy(ev0));
    CUDA_CHECK(cudaEventDestroy(ev1));
    CUDA_CHECK(cudaFree(d_in));
    CUDA_CHECK(cudaFree(d_out));
    CUDA_CHECK(cudaFree(d_partials));
    std::free(h);

    std::printf("\nAll done. v3 speedup vs CPU single thread: %.0fx\n", cpu_ms / ms3);
    return (ok1 && ok2 && ok3) ? 0 : 1;
}
