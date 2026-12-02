// ============================================================================
//  broken_demo.cu —— 事故现场：数据竞争长什么样？
//
//  实验：16384 个线程，每个线程都往同一个 float 里 +1。
//  正确答案应该是 16384。
//
//  对照组：                    atomicAdd  （硬件排队，绝不插队）
//  事故组：裸写 out[0] += val  （读→加→写 三步裸奔，互相践踏）
//
//  跑三次对比，你会看到事故组每次的数都不一样、而且远小于 16384 —— 
//  那就是传说中的 race condition（数据竞争）。
// ============================================================================

#include <cstdio>

// ---------------- 事故组：没有原子保护的裸 += ----------------
__global__ void add_broken(float* out, float val)
{
    out[0] += val;         // 展开是三步：读 out[0] → 加 val → 写回 out[0]
                          // 别的线程随时可能在「读」和「写」之间插进来，
                          // 你写回去的值会覆盖掉别人刚写进去的值 => 丢更新
}

// ---------------- 对照组：atomicAdd ----------------
__global__ void add_atomic(float* out, float val)
{
    atomicAdd(out, val);   // 三步被硬件绑定成一气呵成的一步
}

int main()
{
    float* d;
    cudaMalloc((void**)&d, sizeof(float));

    // ---- 事故组 x3 ----
    std::printf("--- bare += (racy) x3, expect 16384 ---\n");
    for (int r = 0; r < 3; ++r) {
        cudaMemset(d, 0, sizeof(float));
        add_broken<<<64, 256>>>(d, 1.0f);      // 64*256 = 16384 个线程
        cudaDeviceSynchronize();
        float got = 0.f;
        cudaMemcpy(&got, d, sizeof(float), cudaMemcpyDeviceToHost);
        std::printf("run %d : got %8.0f\n", r + 1, got);
    }

    // ---- 对照组 x3 ----
    std::printf("--- atomicAdd x3, expect 16384 ---\n");
    for (int r = 0; r < 3; ++r) {
        cudaMemset(d, 0, sizeof(float));
        add_atomic<<<64, 256>>>(d, 1.0f);
        cudaDeviceSynchronize();
        float got = 0.f;
        cudaMemcpy(&got, d, sizeof(float), cudaMemcpyDeviceToHost);
        std::printf("run %d : got %8.0f\n", r + 1, got);
    }

    cudaFree(d);
    return 0;
}
