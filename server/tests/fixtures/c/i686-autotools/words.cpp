// SPDX-License-Identifier: 0BSD
// iostream, threads, exceptions and std::stoi: what a newer compiler's C++
// library would turn into symbols that the target system does not have.
#include <algorithm>
#include <cstdlib>
#include <iostream>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

int main() {
    std::vector<std::string> v{"3", "1", "2"};
    std::sort(v.begin(), v.end());
    int sum = 0;
    std::thread t([&] {
        for (const auto &s : v) sum += std::stoi(s) + static_cast<int>(std::strtol(s.c_str(), nullptr, 10));
    });
    t.join();
    try {
        throw std::runtime_error("caught");
    } catch (const std::exception &e) {
        std::cout << e.what() << " sum=" << sum << " ptr=" << sizeof(void *) << std::endl;
    }
}
