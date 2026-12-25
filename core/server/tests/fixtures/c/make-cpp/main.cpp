// SPDX-License-Identifier: 0BSD
// Counts words in a fixed string. Plain Makefile project for Koval's C backend tests.
#include <iostream>
#include <sstream>
#include <string>

int main() {
    std::istringstream in("the quick brown fox jumps over the lazy dog");
    std::string w;
    int n = 0;
    while (in >> w) ++n;
    std::cout << "wordcount " << n << "\n";
    return 0;
}
