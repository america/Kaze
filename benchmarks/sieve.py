n = 1000000
flags = [1] * (n + 1)
flags[0] = 0
flags[1] = 0
p = 2
while p * p <= n:
    if flags[p] == 1:
        j = p * p
        while j <= n:
            flags[j] = 0
            j += p
    p += 1
count = 0
k = 2
while k <= n:
    if flags[k] == 1:
        count += 1
    k += 1
print(count)
